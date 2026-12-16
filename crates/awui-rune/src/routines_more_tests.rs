//! Runtime proof for the routines dialog's completion (`RoutinesDialog.tsx`):
//! the stops and webhook on create, editing an existing routine without losing
//! its secret or enabled flag, the once-at validation, copyable webhook
//! URL/secret, a run row opening its chat, and heartbeat halted/detail. Each
//! drives the real `Runtime` against a loopback fake; memory prefs only.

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
    panic!("state never settled ({what}): busy={} error={:?} editing={:?} session={:?} open={}",
        rt.state.routines.busy, rt.state.routines.error, rt.state.routines.editing,
        rt.state.session.as_ref().map(|session| session.chat_id.clone()), rt.state.routines.open);
}

fn fake_routines() -> serde_json::Value {
    let now = crate::wall_ms();
    serde_json::json!({"routines": [
        {"id":"morning","name":"Morning review","prompt":"Review yesterday.","harnessId":"pi","workspaceId":"w","cadence":{"kind":"daily","hour":9,"minute":0},"precheck":"git diff --quiet || true","timezone":"Europe/Berlin","botId":"atlas","roomId":null,"enabled":true,"until":null,"maxRuns":null,"graceMinutes":30,"halted":null,"hook":{"secret":"s3cret-example","header":"x-github-event","headerValue":"pull_request","path":"action","pathValue":"opened","dedupePath":"delivery"},"nextRunAt":now + 14_400_000.0,"lastRunAt":now - 86_400_000.0,"lastRunOutcome":"posted","lastRunDetail":"Two checks passed."},
        {"id":"weekly","name":"Release evidence","prompt":"Collect evidence.","harnessId":"claude","workspaceId":"w","cadence":{"kind":"weekly","weekday":5,"hour":17,"minute":30},"precheck":"","timezone":"","botId":"scout","roomId":"release","enabled":false,"until":null,"maxRuns":12,"graceMinutes":0,"halted":"Stopped: its last three slots were missed beyond grace.","hook":null,"nextRunAt":now + 86_400_000.0,"lastRunAt":null,"lastRunOutcome":null,"lastRunDetail":null}
    ]})
}

fn spawn_fake() -> (String, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (seen_tx, seen_rx) = mpsc::channel::<String>();
    std::thread::spawn(move || loop {
        let (mut socket, _) = listener.accept().unwrap();
        let got = read_request(&mut socket);
        let head = got.lines().next().unwrap_or_default().to_string();
        let body = got.split("\r\n\r\n").nth(1).unwrap_or_default().to_string();
        if !head.contains("/events") { let _ = seen_tx.send(format!("{head}\n{body}")); }
        if head.starts_with("GET /api/routines/runs") {
            respond(&mut socket, r#"{"runs":[{"id":"run1","routineId":"morning","outcome":"posted","detail":"Checked the room transcript.","chatId":"chat-9","startedAt":1799900000000}]}"#, "application/json");
        } else if head.starts_with("GET /api/routines ") || head.starts_with("GET /api/routines HTTP") {
            respond(&mut socket, &fake_routines().to_string(), "application/json");
        } else if head.starts_with("PUT /api/routines") {
            respond(&mut socket, &body, "application/json");
        } else if head.starts_with("GET /api/heartbeats") {
            let now = crate::wall_ms();
            respond(&mut socket, &serde_json::json!({"heartbeats":[{"id":"hb1","name":"Check CI","intervalMs":300000,"cancelledAt":null,"halted":"The owning chat ended.","nextRunAt":now + 300_000.0,"ownerSessionId":"sess-1","lastRunOutcome":"failed","lastRunDetail":"CI is red."}]}).to_string(), "application/json");
        } else if head.starts_with("GET /api/sessions ") || head.starts_with("GET /api/sessions HTTP") {
            respond(&mut socket, r#"{"workspaces":[{"id":"w","path":"/tmp/awui","name":"awui"}],"sessions":[],"errors":[]}"#, "application/json");
        } else if head.starts_with("GET /api/chats/chat-9 ") || head.starts_with("GET /api/chats/chat-9 HTTP") {
            respond(&mut socket, r#"{"chatId":"chat-9","harnessId":"pi","sessionId":"pi:native-9","title":"Morning review run","status":"idle","workspace":{"id":"w","path":"/tmp/awui","name":"awui"},"config":{},"capabilities":{},"items":[],"pending":[]}"#, "application/json");
        } else if head.contains("/events") {
            respond(&mut socket, "", "text/event-stream");
        } else if head.starts_with("POST /api/routines/") {
            respond(&mut socket, r#"{"ok":true}"#, "application/json");
        } else {
            respond(&mut socket, r#"{"ok":true}"#, "application/json");
        }
    });
    (base, seen_rx)
}

fn drained(seen: &mpsc::Receiver<String>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(request) = seen.try_recv() { out.push(request); }
    out
}

fn routines_state(base: &str) -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.player.no_stream = true;
    s.base = Some(base.to_string());
    s.team = team_ui::TeamState::sample();
    s.team.loading = true;
    s
}

fn runtime(s: State) -> rune::Runtime<State> {
    rune::Runtime::new(s, crate::view, (1280.0, 1700.0), rune::Env::new(true, 1.0))
}

/// Scroll the dialog so the key is inside its viewport, then click it.
fn press(rt: &mut rune::Runtime<State>, key: &str) {
    let key = key.to_string();
    rt.update(|_s, tx| tx.scroll_into_view_in("routines-scroll", key.clone()));
    rt.frame(0.0);
    rt.click(&key);
}

fn open_dialog(rt: &mut rune::Runtime<State>) {
    rt.update(|s, _| crate::routines_ui::open(s));
    settle(rt, "routines load", |s| s.routines.list.is_some());
    rt.frame(0.0);
}

#[test]
fn create_sends_stops_webhook_and_chosen_cron_preset() {
    let (base, seen) = spawn_fake();
    let mut rt = runtime(routines_state(&base));
    open_dialog(&mut rt);
    rt.update(|s, _| {
        s.routines.name.text = "Nightly checks".into();
        s.routines.prompt.text = "Run the checks.".into();
        s.routines.harness.text = "pi".into();
        s.routines.workspace.text = "w".into();
        s.routines.until.text = "2027-01-31".into();
        s.routines.max_runs.text = "10".into();
        s.routines.grace.text = "45".into();
        s.routines.hook_header_value.text = "pull_request".into();
        s.routines.hook_path.text = "action".into();
        s.routines.hook_path_value.text = "opened".into();
    });
    press(&mut rt, "routine-kind-cron");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("routine-cron-preset-0 9 * * 1-5")), "cron presets are drawn");
    press(&mut rt, "routine-cron-preset-0 9 * * 1-5");
    rt.frame(0.0);
    assert_eq!(rt.state.routines.cron.text, "0 9 * * 1-5");
    press(&mut rt, "routine-hook-on");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("routine-row-hook-header")), "webhook fields appear");
    press(&mut rt, "routine-create");
    settle(&mut rt, "create", |s| !s.routines.busy && s.routines.name.text.is_empty() && s.routines.error.is_none());
    let requests = drained(&seen);
    let joined = requests.join("\n---\n");
    let put = requests.iter().find(|r| r.starts_with("PUT /api/routines HTTP")).expect("PUT body");
    let body: serde_json::Value = serde_json::from_str(put.split("\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["cadence"], serde_json::json!({"kind":"cron","expr":"0 9 * * 1-5"}), "preset cadence: {joined}");
    let expected_until = awui_view::session_groups::parse_local_datetime("2027-01-31T23:59", crate::local_offset_ms()).unwrap();
    assert_eq!(body["until"].as_f64(), Some(expected_until), "until at end of day: {joined}");
    assert_eq!(body["maxRuns"].as_f64(), Some(10.0), "maxRuns: {joined}");
    assert_eq!(body["graceMinutes"].as_f64(), Some(45.0), "grace: {joined}");
    assert_eq!(body["hook"], serde_json::json!({"secret":"","header":"x-github-event","headerValue":"pull_request","path":"action","pathValue":"opened","dedupePath":""}), "hook: {joined}");
}

#[test]
fn edit_keeps_secret_and_enabled_copy_copies_and_run_opens_its_chat() {
    let (base, seen) = spawn_fake();
    let mut rt = runtime(routines_state(&base));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    open_dialog(&mut rt);

    // The list says the web's rows: halted, precheck, webhook URL/secret, heartbeat halted + detail.
    let texts: Vec<String> = rt.elements().iter().filter_map(|e| e.text.clone()).collect();
    assert!(texts.iter().any(|t| t.contains("Stopped: its last three slots")), "halted row: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("precheck: git diff --quiet")), "precheck row: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("The owning chat ended.")), "heartbeat halted: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("CI is red.")), "heartbeat detail: {texts:?}");

    rt.click("routine-hook-url-copy-morning");
    settle(&mut rt, "copy url", |s| s.transcript.copied.is_some());
    assert_eq!(clipboard.text().as_deref().map(String::as_str), Some(format!("{base}/api/hooks/morning").as_str()), "webhook URL copied");
    rt.click("routine-hook-secret-copy-morning");
    settle(&mut rt, "copy secret", |s| s.transcript.copied.is_some());
    assert_eq!(clipboard.text().as_deref().map(String::as_str), Some("s3cret-example"), "webhook secret copied");

    // Edit Morning review: the form fills from the routine, hook included.
    press(&mut rt, "routine-edit-morning");
    rt.frame(0.0);
    assert_eq!(rt.state.routines.editing.as_deref(), Some("morning"));
    assert_eq!(rt.state.routines.name.text, "Morning review");
    assert!(rt.state.routines.hook_on);
    assert_eq!(rt.state.routines.editing_hook_secret, "s3cret-example");
    assert_eq!(rt.state.routines.grace.text, "30");
    assert_eq!(rt.state.routines.bot.text, "atlas");
    rt.update(|s, _| s.routines.grace.text = "15".into());
    rt.frame(0.0);
    press(&mut rt, "routine-create");
    settle(&mut rt, "edit save", |s| !s.routines.busy && s.routines.editing.is_none() && s.routines.error.is_none());
    let requests = drained(&seen);
    let joined = requests.join("\n---\n");
    let put = requests.iter().filter(|r| r.starts_with("PUT /api/routines HTTP")).last().expect("PUT body");
    let body: serde_json::Value = serde_json::from_str(put.split("\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["id"], serde_json::json!("morning"), "edit id: {joined}");
    assert_eq!(body["enabled"], serde_json::json!(true), "enabled preserved: {joined}");
    assert_eq!(body["hook"]["secret"], serde_json::json!("s3cret-example"), "secret preserved: {joined}");
    assert_eq!(body["graceMinutes"].as_f64(), Some(15.0), "grace edited: {joined}");

    // The run row's Open adopts the run's chat and closes the dialog.
    settle(&mut rt, "reload after edit", |s| s.routines.list.as_ref().is_some_and(|list| list.iter().any(|r| r["id"].as_str() == Some("morning"))));
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("routine-run-open-run1")), "run Open is drawn");
    press(&mut rt, "routine-run-open-run1");
    settle(&mut rt, "open run chat", |s| s.session.as_ref().is_some_and(|session| session.chat_id == "chat-9") && !s.routines.open);
    let requests = drained(&seen);
    assert!(requests.iter().any(|r| r.starts_with("GET /api/chats/chat-9 HTTP")), "chat route: {:?}", requests.join("\n"));
}

#[test]
fn once_at_refuses_a_past_and_an_unparseable_time_without_sending() {
    let (base, seen) = spawn_fake();
    let mut rt = runtime(routines_state(&base));
    open_dialog(&mut rt);
    rt.update(|s, _| {
        s.routines.name.text = "One off".into();
        s.routines.prompt.text = "Run once.".into();
        s.routines.harness.text = "pi".into();
        s.routines.workspace.text = "w".into();
        s.routines.once.text = "2000-01-01T09:00".into();
    });
    press(&mut rt, "routine-kind-once");
    rt.frame(0.0);
    assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("routine-row-once")), "Once at field is drawn");
    press(&mut rt, "routine-create");
    rt.frame(0.0);
    let error = rt.state.routines.error.clone().unwrap_or_default();
    assert!(error.contains("in the future"), "past once refused in web words: {error}");
    rt.update(|s, _| s.routines.once.text = "not-a-date".into());
    rt.frame(0.0);
    press(&mut rt, "routine-create");
    rt.frame(0.0);
    let error = rt.state.routines.error.clone().unwrap_or_default();
    assert!(error.contains("Once at takes"), "unparseable once refused: {error}");
    let requests = drained(&seen);
    assert!(!requests.iter().any(|r| r.starts_with("PUT /api/routines HTTP")), "nothing sent: {:?}", requests.join("\n"));
}
