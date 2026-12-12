//! The past-prompt and server-content commands against a scripted HTTP transport: the exact route,
//! body and answer, the branch that opens a new chat, and the refusals a person sees as a notice.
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
                    let reason = match status { 200 => "OK", 201 => "Created", 400 => "Bad Request", 404 => "Not Found", 500 => "Internal Server Error", _ => "Error" };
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
            if count == 0 {
                return None;
            }
            data.extend_from_slice(&buffer[..count]);
            let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") else { continue };
            let head = String::from_utf8_lossy(&data[..end]).to_string();
            let length = head.lines().find_map(|line| {
                let lower = line.to_ascii_lowercase();
                lower.strip_prefix("content-length:").and_then(|value| value.trim().parse::<usize>().ok())
            }).unwrap_or(0);
            let start = end + 4;
            if data.len() >= start + length {
                return Some((head, String::from_utf8_lossy(&data[start..start + length]).to_string()));
            }
        }
    }
}

use serde_json::{json, Value};
use server::{Fake, Request};

fn snapshot(chat: &str, title: &str, items: Value, config: Value, capabilities: Value) -> Value {
    json!({
        "chatId": chat, "harnessId": "fake", "sessionId": "native-1", "status": "idle", "title": title,
        "workspace": {"id": "project", "name": "Project", "path": "/tmp/project"},
        "items": items, "queue": {"steering": [], "followUp": []}, "pending": [],
        "config": config, "capabilities": capabilities, "checkpoints": [1, 2]
    })
}

fn config() -> Value {
    json!({
        "model": "fake/echo", "thinkingLevel": "low",
        "models": [{"key": "fake/echo", "provider": "fake", "id": "echo", "name": "Echo"}],
        "thinkingLevels": ["low", "high"], "permissionModes": []
    })
}

fn caps(rewind: bool, fork: bool) -> Value {
    json!({
        "supportsRewind": rewind, "supportsFork": fork, "supportsModelSelection": true,
        "supportsThinkingLevel": true, "supportsCompact": true, "supportsRename": true, "supportsBranches": true
    })
}

fn items() -> Value {
    json!([
        {"kind": "user", "id": "u1", "text": "first prompt", "at": 1_000},
        {"kind": "assistant", "id": "a1", "text": "first answer", "thinking": "secret thought", "streaming": false, "at": 1_100, "endedAt": 1_200},
        {"kind": "user", "id": "u2", "text": "second prompt", "at": 2_000},
        {"kind": "assistant", "id": "a2", "text": "second answer", "thinking": "", "streaming": false, "at": 2_100, "endedAt": 2_200}
    ])
}

fn with_transport(value: Value, fake: &Fake) -> awui_tui::app::App {
    let mut app = awui_tui::app::App::recorded_snapshot(value);
    app.set_recorded_transport(&fake.base);
    app
}

fn joined(pane: &awui_tui::request_pane::Pane) -> String {
    pane.rows.iter().map(|row| row.text.as_str()).collect::<Vec<_>>().join("\n")
}

fn requests(fake: &Fake) -> Vec<Request> {
    std::iter::from_fn(|| fake.requests.try_recv().ok()).collect()
}

fn matching<'a>(requests: &'a [Request], filter: impl Fn(&Request) -> bool) -> Vec<&'a Request> {
    requests.iter().filter(|request| filter(request)).collect()
}

#[test]
fn retry_replaces_the_prompt_where_the_harness_can_rewind() {
    let fake = server::fake(|method, path, _| {
        if method == "POST" && path.ends_with("/rewind") { (200, "{}".into()) } else { (404, json!({"error": "not scripted"}).to_string()) }
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    let outcome = awui_tui::actions::Command::Retry { through: 2 }.run(&mut app);
    let awui_tui::actions::Outcome::Done(message) = outcome else { panic!("retry did not finish: {outcome:?}") };
    assert!(message.contains("Replaced message 2"), "{message}");
    let sent = requests(&fake);
    let sent = matching(&sent, |request| request.path.ends_with("/rewind"));
    assert_eq!(sent.len(), 1, "one rewind call: {sent:?}");
    let body: Value = serde_json::from_str(&sent[0].body).expect("rewind body");
    assert_eq!((body["turn"].as_u64(), body["text"].as_str()), (Some(2), Some("second prompt")));
}

#[test]
fn retry_branches_and_resends_when_the_harness_cannot_rewrite() {
    let branch = snapshot("fork-1", "One", items(), json!({
        "model": "fake/other", "thinkingLevel": "high",
        "models": [{"key": "fake/echo", "provider": "fake", "id": "echo", "name": "Echo"}, {"key": "fake/other", "provider": "fake", "id": "other", "name": "Other"}],
        "thinkingLevels": ["low", "high"], "permissionModes": []
    }), caps(false, true));
    let fake = server::fake(move |method, path, _| match (method, path) {
        ("POST", path) if path.ends_with("/fork") => (200, branch.to_string()),
        ("GET", "/api/chats/fork-1") => (200, branch.to_string()),
        ("PATCH", "/api/chats/fork-1/config") => (200, json!({"model": "fake/echo", "thinkingLevel": "low", "models": [], "thinkingLevels": [], "permissionModes": []}).to_string()),
        ("POST", "/api/chats/fork-1/messages") => (200, "{}".into()),
        _ => (404, json!({"error": "not scripted"}).to_string()),
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(false, true)), &fake);
    let outcome = awui_tui::actions::Command::Retry { through: 2 }.run(&mut app);
    let awui_tui::actions::Outcome::Done(message) = outcome else { panic!("branch retry did not finish: {outcome:?}") };
    assert!(message.contains("Branched from before message 2"), "{message}");
    assert_eq!(app.session.as_ref().map(|session| session.chat_id.as_str()), Some("fork-1"));
    let all = requests(&fake);
    let fork = matching(&all, |request| request.path.ends_with("/fork"));
    let body: Value = serde_json::from_str(&fork[0].body).expect("fork body");
    assert_eq!(body["through"].as_u64(), Some(1));
    let patch = matching(&all, |request| request.method == "PATCH");
    let patch_body: Value = serde_json::from_str(&patch[0].body).expect("patch body");
    assert_eq!(patch_body, json!({"model": "fake/echo", "thinkingLevel": "low"}));
    let send = matching(&all, |request| request.path.ends_with("/messages"));
    let send_body: Value = serde_json::from_str(&send[0].body).expect("send body");
    assert_eq!(send_body["text"], "second prompt");
}

#[test]
fn fork_opens_the_new_chat_in_a_tab_of_its_own() {
    let mut branch = snapshot("fork-9", "Fork", items(), config(), caps(true, true));
    branch["sessionId"] = json!("native-fork");
    let fake = server::fake(move |method, path, _| match (method, path) {
        ("POST", path) if path.ends_with("/fork") => (200, branch.to_string()),
        ("GET", "/api/chats/fork-9") => (200, branch.to_string()),
        _ => (404, json!({"error": "not scripted"}).to_string()),
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    let outcome = awui_tui::actions::Command::Fork { through: 1 }.run(&mut app);
    assert!(matches!(outcome, awui_tui::actions::Outcome::Done(_)), "{outcome:?}");
    assert_eq!(app.tabs.tabs.len(), 2, "the source tab is kept beside the fork");
    assert_eq!(app.session.as_ref().map(|session| session.chat_id.as_str()), Some("fork-9"));
}

#[test]
fn copy_takes_the_answer_and_the_turn_markdown_without_the_thought() {
    let fake = server::fake(|_, _, _| (404, "{}".into()));
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    let awui_tui::actions::Outcome::Copied { label, text } = awui_tui::actions::Command::CopyAnswer.run(&mut app) else {
        panic!("copy answer failed");
    };
    assert_eq!((label.as_str(), text.as_str()), ("The last answer", "second answer"));
    let awui_tui::actions::Outcome::Copied { text, .. } = awui_tui::actions::Command::CopyTurn.run(&mut app) else {
        panic!("copy turn failed");
    };
    assert!(text.contains("## Prompt") && text.contains("second prompt") && text.contains("## Answer"), "{text}");
    assert!(!text.contains("secret thought"), "thinking never enters the copied turn: {text}");
    let sequence = awui_tui::conversation_ops::osc52(&text);
    assert!(sequence.starts_with("\u{1b}]52;c;") && sequence.ends_with("\u{1b}\\"));
}

#[test]
fn model_refresh_posts_and_reads_the_new_catalogue_back() {
    let refreshed = snapshot("recorded", "One", items(), json!({
        "model": "fake/echo", "thinkingLevel": "low",
        "models": [{"key": "fake/echo", "provider": "fake", "id": "echo", "name": "Echo"}, {"key": "fake/new", "provider": "fake", "id": "new", "name": "New"}],
        "thinkingLevels": ["low"], "permissionModes": []
    }), caps(true, true));
    let fake = server::fake(move |method, path, _| match (method, path) {
        ("POST", "/api/chats/recorded/models/refresh") => (200, "{}".into()),
        ("GET", "/api/chats/recorded") => (200, refreshed.to_string()),
        _ => (404, json!({"error": "not scripted"}).to_string()),
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    let outcome = awui_tui::actions::Command::RefreshModels.run(&mut app);
    assert!(matches!(outcome, awui_tui::actions::Outcome::Done(_)), "{outcome:?}");
    let all = requests(&fake);
    assert_eq!(matching(&all, |request| request.path.ends_with("/models/refresh")).len(), 1);
    let models = app.chat_config().expect("config").models;
    assert!(models.iter().any(|model| model.key == "fake/new"), "{models:?}");
}

#[test]
fn refresh_reloads_the_listing_and_the_open_chat() {
    let renamed = snapshot("recorded", "Renamed", items(), config(), caps(true, true));
    let listing = json!({
        "workspaces": [{"id": "project", "name": "Project", "path": "/tmp/project"}],
        "sessions": [{"id": "native-1", "harnessId": "fake", "title": "Renamed", "updatedAt": "2026-12-12T00:00:00Z", "workspaceId": "project"}]
    });
    let fake = server::fake(move |method, path, _| match (method, path) {
        ("GET", "/api/sessions") => (200, listing.to_string()),
        ("GET", "/api/chats/recorded") => (200, renamed.to_string()),
        _ => (404, json!({"error": "not scripted"}).to_string()),
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    let outcome = awui_tui::actions::Command::RefreshPanel.run(&mut app);
    assert!(matches!(outcome, awui_tui::actions::Outcome::Done(_)), "{outcome:?}");
    assert_eq!(app.overview.sessions.first().map(|session| session.title.as_str()), Some("Renamed"));
    assert_eq!(app.session.as_ref().and_then(|session| session.value.get("title")).and_then(Value::as_str), Some("Renamed"));
    assert!(!app.rows.is_empty(), "the sidebar rows are rebuilt");
}

#[test]
fn search_queries_every_chat_and_lists_real_hits() {
    let fake = server::fake(|method, path, _| {
        if method == "GET" && path.starts_with("/api/sessions/search") {
            (200, json!({
                "results": [{
                    "session": {"id": "native-7", "harnessId": "omp", "title": "Fix deploy", "updatedAt": "2026-12-12T00:00:00Z", "workspaceId": "project", "liveChatId": null},
                    "hits": [{"kind": "answer", "turn": 2, "snippet": "the deploy script failed on node 22", "ranges": []}],
                    "more": 0
                }],
                "workspaces": [{"id": "project", "name": "Project", "path": "/tmp/project"}],
                "scanned": 3, "total": 3
            }).to_string())
        } else {
            (404, json!({"error": "not scripted"}).to_string())
        }
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    awui_tui::palette::open_search(&mut app);
    for character in "deploy".chars() {
        app.palette.as_mut().expect("search sheet").insert(character);
    }
    awui_tui::palette::accept(&mut app);
    let palette = app.palette.as_ref().expect("results sheet");
    assert!(palette.title.contains("deploy"), "{}", palette.title);
    assert!(palette.matches().iter().any(|entry| entry.item.label == "Fix deploy"), "{:?}", palette.matches());
    assert!(palette.matches().iter().any(|entry| matches!(&entry.action, awui_tui::palette::PaletteAction::OpenFound { session, .. } if session == "native-7")));
    let all = requests(&fake);
    let queries = matching(&all, |request| request.path.starts_with("/api/sessions/search"));
    assert_eq!(queries.len(), 1);
    assert!(queries[0].path.contains("q=deploy"), "{}", queries[0].path);
}

#[test]
fn search_with_no_hit_or_a_server_error_is_a_notice_not_a_blank_sheet() {
    let empty = server::fake(|_, _, _| (200, json!({"results": [], "workspaces": [], "scanned": 4, "total": 4}).to_string()));
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &empty);
    awui_tui::palette::search(&mut app, "nothing");
    assert!(app.notice.contains("No chat contains"), "{}", app.notice);
    assert!(app.palette.is_none());

    let broken = server::fake(|_, _, _| (500, json!({"error": "index unavailable"}).to_string()));
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &broken);
    awui_tui::palette::search(&mut app, "deploy");
    assert!(app.notice.contains("Could not search chats"), "{}", app.notice);
    assert!(app.notice.contains("index unavailable"), "{}", app.notice);
}

#[test]
fn edit_loads_the_prompt_and_replaces_it_through_the_server() {
    let fake = server::fake(|method, path, _| {
        if method == "POST" && path.ends_with("/rewind") { (200, "{}".into()) } else { (404, json!({"error": "not scripted"}).to_string()) }
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    awui_tui::palette::open_edit(&mut app, 2);
    assert_eq!(app.palette.as_ref().map(|palette| palette.query.as_str()), Some("second prompt"));
    for _ in 0.."second prompt".len() {
        app.palette.as_mut().expect("edit sheet").backspace();
    }
    for character in "edited prompt".chars() {
        app.palette.as_mut().expect("edit sheet").insert(character);
    }
    awui_tui::palette::accept(&mut app);
    let all = requests(&fake);
    let sent = matching(&all, |request| request.path.ends_with("/rewind"));
    let body: Value = serde_json::from_str(&sent[0].body).expect("rewind body");
    assert_eq!((body["turn"].as_u64(), body["text"].as_str()), (Some(2), Some("edited prompt")));
    assert!(app.notice.contains("Replaced message 2"), "{}", app.notice);
}

#[test]
fn open_file_lists_the_project_picks_one_and_shows_its_real_text_or_refusal() {
    let fake = server::fake(|method, path, _| match (method, path) {
        ("GET", path) if path.starts_with("/api/workspaces/project/files") => (200, json!({"files": ["src/main.rs"]}).to_string()),
        ("GET", path) if path.starts_with("/api/workspaces/project/file") && path.contains("missing") => (404, json!({"error": "No such file"}).to_string()),
        ("GET", path) if path.starts_with("/api/workspaces/project/file") => (200, json!({"path": "src/main.rs", "size": 13, "text": "fn main() {}\n", "binary": false, "truncated": false, "lines": 1}).to_string()),
        _ => (404, json!({"error": "No such file"}).to_string()),
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    awui_tui::palette::open_file_picker(&mut app);
    assert!(app.palette.as_ref().is_some_and(|palette| palette.matches().iter().any(|entry| entry.item.label == "src/main.rs")));
    awui_tui::palette::accept(&mut app);
    let palette = app.palette.as_ref().expect("file content");
    assert_eq!(palette.title, "File · src/main.rs");
    assert!(palette.matches().iter().any(|entry| entry.item.label.contains("fn main() {}")), "{:?}", palette.matches());

    let outcome = awui_tui::actions::Command::OpenFile { path: "missing.rs".into() }.run(&mut app);
    let awui_tui::actions::Outcome::Pane(pane) = outcome else { panic!("missing file is not a pane: {outcome:?}") };
    assert!(pane.error.as_deref().is_some_and(|error| error.contains("No such file")), "{pane:?}");
}

#[test]
fn timing_and_usage_are_measured_rows_from_the_server_and_the_view_model() {
    let timed = json!([
        {"kind": "user", "id": "u1", "text": "run the tests", "at": 1_000},
        {"kind": "tool", "id": "t1", "name": "bash", "args": "{\"command\":\"cargo test\"}", "status": "done", "output": "", "truncated": false, "category": "command", "summary": "cargo test", "paths": [], "at": 1_100, "endedAt": 1_600},
        {"kind": "tool", "id": "t2", "name": "read", "args": "{}", "status": "done", "output": "", "truncated": false, "category": "read", "summary": "Read src/main.rs", "paths": [], "at": 1_700, "endedAt": 1_750},
        {"kind": "assistant", "id": "a1", "text": "Tests pass.", "thinking": "", "streaming": false, "at": 1_800, "endedAt": 1_900}
    ]);
    let report = json!({
        "days": 7, "scanned": 5, "total": 5,
        "totals": {"input": 10_000, "cachedInput": 2_000, "cacheWrite": 0, "output": 400, "cost": 0.42, "calls": 3, "unpriced": 0, "sessions": 2},
        "byHarness": [{"harnessId": "omp", "totals": {"input": 12_400, "cachedInput": 0, "cacheWrite": 0, "output": 0, "cost": 0.42, "calls": 3, "unpriced": 0}, "sessions": 2}],
        "byModel": [{"model": "opus", "harnesses": ["omp"], "totals": {"input": 12_400, "cachedInput": 0, "cacheWrite": 0, "output": 0, "cost": 0.42, "calls": 3, "unpriced": 0}}],
        "byDay": [{"day": "2026-12-12", "totals": {"input": 12_400, "cachedInput": 0, "cacheWrite": 0, "output": 0, "cost": 0.42, "calls": 3, "unpriced": 0}, "tokensByHarness": {"omp": 12_400}}],
        "top": [{"session": {"id": "native-1", "harnessId": "omp", "title": "Big chat", "updatedAt": "2026-12-12T00:00:00Z"}, "totals": {"input": 12_400, "cachedInput": 0, "cacheWrite": 0, "output": 0, "cost": 0.42, "calls": 3, "unpriced": 0}}]
    });
    let fake = server::fake(move |method, path, _| {
        if method == "GET" && path.starts_with("/api/usage") { (200, report.to_string()) } else { (404, json!({"error": "not scripted"}).to_string()) }
    });
    let app = with_transport(snapshot("recorded", "One", timed, config(), caps(true, true)), &fake);
    let timing = awui_tui::request_pane::timing(&app, 1);
    let timing_text = joined(&timing);
    assert!(timing_text.contains("cargo test"), "{timing_text}");
    assert!(timing_text.contains("Read src/main.rs"), "{timing_text}");
    assert!(timing_text.contains("slowest call"), "{timing_text}");
    let usage = awui_tui::request_pane::usage(&app, 7);
    let usage_text = joined(&usage);
    assert!(usage_text.contains("12k tokens"), "{usage_text}");
    assert!(usage_text.contains("$0.42"), "{usage_text}");
    assert!(usage_text.contains("omp") && usage_text.contains("opus") && usage_text.contains("Big chat"), "{usage_text}");
    let all = requests(&fake);
    let calls = matching(&all, |request| request.path.starts_with("/api/usage"));
    assert_eq!(calls.len(), 1);
    assert!(calls[0].path.contains("days=7"), "{}", calls[0].path);
}

#[test]
fn the_palette_offers_every_implemented_command_and_still_names_the_missing_surfaces() {
    let fake = server::fake(|_, _, _| (404, "{}".into()));
    let app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    let entries = awui_tui::palette::catalogue(&app);
    for id in ["retry", "edit", "fork", "copy-answer", "copy-turn", "timing", "usage", "open-file", "search-chats", "refresh", "refresh-models"] {
        let entry = entries.iter().find(|entry| entry.item.id == id).unwrap_or_else(|| panic!("no {id} row: {:?}", entries.iter().map(|entry| &entry.item.id).collect::<Vec<_>>()));
        assert!(!matches!(entry.action, awui_tui::palette::PaletteAction::Unavailable(_)), "{id} still claims to be unsupported");
        assert!(entry.disabled.is_none(), "{id} is disabled: {:?}", entry.disabled);
    }
    // Active work and the info panel are real work panes since 36a2cc56; the rest name their missing surface.
    for id in ["active-work", "panel"] {
        let entry = entries.iter().find(|entry| entry.item.id == id).unwrap_or_else(|| panic!("no {id} row"));
        assert!(!matches!(entry.action, awui_tui::palette::PaletteAction::Unavailable(_)), "{id} still claims to be unsupported");
    }
    // Surfaces whose drawing really is absent stay visible and honest, never aliased to another key.
    for id in ["branches", "run", "quote", "edit-draft", "timeline", "compare", "worktrees", "glass", "presets"] {
        let entry = entries.iter().find(|entry| entry.item.id == id).unwrap_or_else(|| panic!("no {id} row"));
        assert!(matches!(entry.action, awui_tui::palette::PaletteAction::Unavailable(_)), "{id} lost its explicit reason");
    }
}

#[test]
fn ctrl_k_reaches_retry_through_the_real_key_dispatch() {
    let fake = server::fake(|method, path, _| {
        if method == "POST" && path.ends_with("/rewind") { (200, "{}".into()) } else { (404, json!({"error": "not scripted"}).to_string()) }
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    app.action(awui_tui::input::Action::OpenPalette, 30);
    for character in "Retry the last message".chars() {
        app.action(awui_tui::input::Action::PaletteInsert(character), 30);
    }
    let selected = app.palette.as_ref().and_then(|palette| palette.selected()).expect("retry row");
    assert_eq!(selected.item.id, "retry", "{:?}", app.palette.as_ref().unwrap().matches().iter().map(|entry| &entry.item.id).collect::<Vec<_>>());
    app.action(awui_tui::input::Action::PickerAccept, 30);
    let all = requests(&fake);
    assert_eq!(matching(&all, |request| request.path.ends_with("/rewind")).len(), 1);
    assert!(app.notice.contains("Replaced message 2"), "{}", app.notice);
}

#[test]
fn ctrl_k_opens_the_search_sheet_and_its_typed_query_hits_the_server() {
    let fake = server::fake(|method, path, _| {
        if method == "GET" && path.starts_with("/api/sessions/search") {
            (200, json!({"results": [], "workspaces": [], "scanned": 2, "total": 2}).to_string())
        } else {
            (404, json!({"error": "not scripted"}).to_string())
        }
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    app.action(awui_tui::input::Action::OpenPalette, 30);
    for character in "Search every chat".chars() {
        app.action(awui_tui::input::Action::PaletteInsert(character), 30);
    }
    assert_eq!(app.palette.as_ref().and_then(|palette| palette.selected()).map(|entry| entry.item.id.as_str()), Some("search-chats"));
    app.action(awui_tui::input::Action::PickerAccept, 30);
    assert!(app.palette.as_ref().is_some_and(|palette| palette.title.starts_with("Search every chat")), "{:?}", app.palette.as_ref().map(|palette| &palette.title));
    for character in "deploy".chars() {
        app.action(awui_tui::input::Action::PaletteInsert(character), 30);
    }
    app.action(awui_tui::input::Action::PickerAccept, 30);
    let all = requests(&fake);
    let queries = matching(&all, |request| request.path.starts_with("/api/sessions/search"));
    assert_eq!(queries.len(), 1, "{all:?}");
    assert!(queries[0].path.contains("q=deploy"), "{}", queries[0].path);
    assert!(app.notice.contains("No chat contains"), "{}", app.notice);
}

#[test]
fn server_refusals_leave_the_chat_alone_and_say_what_failed() {
    let fake = server::fake(|_, _, _| (500, json!({"error": "harness went away"}).to_string()));
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    let outcome = awui_tui::actions::Command::Retry { through: 2 }.run(&mut app);
    let awui_tui::actions::Outcome::Failed(error) = outcome else { panic!("a refusal is not success: {outcome:?}") };
    assert!(error.contains("harness went away"), "{error}");
    assert_eq!(app.session.as_ref().map(|session| session.chat_id.as_str()), Some("recorded"), "the open chat is untouched");

    let outcome = awui_tui::actions::Command::Fork { through: 1 }.run(&mut app);
    assert!(matches!(outcome, awui_tui::actions::Outcome::Failed(_)), "{outcome:?}");
    assert_eq!(app.tabs.tabs.len(), 1, "a refused fork opens no tab");

    let outcome = awui_tui::actions::Command::RefreshModels.run(&mut app);
    let awui_tui::actions::Outcome::Failed(error) = outcome else { panic!("a refused refresh is not success: {outcome:?}") };
    assert!(error.contains("harness went away"), "{error}");
}

#[test]
fn the_palette_and_a_content_surface_draw_their_real_rows() {
    let fake = server::fake(|method, path, _| match (method, path) {
        ("GET", path) if path.starts_with("/api/workspaces/project/files") => (200, json!({"files": ["src/main.rs"]}).to_string()),
        ("GET", path) if path.starts_with("/api/workspaces/project/file") => (200, json!({"path": "src/main.rs", "size": 13, "text": "fn main() {}\n", "binary": false, "truncated": false, "lines": 1}).to_string()),
        _ => (404, json!({"error": "No such file"}).to_string()),
    });
    let app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);
    let mut ui = atui_support::mount(app, 120, 40);
    awui_tui::palette::open(&mut ui.app);
    for character in "Search every chat".chars() {
        ui.app.palette.as_mut().expect("command palette").insert(character);
    }
    ui.draw();
    ui.show("Search every chat");
    awui_tui::palette::open_file_picker(&mut ui.app);
    ui.draw();
    ui.show("src/main.rs");
    awui_tui::palette::accept(&mut ui.app);
    ui.draw();
    ui.show("File · src/main.rs");
    ui.show("fn main() {}");
}

#[test]
fn the_palette_runs_usage_timing_and_the_edit_sheet() {
    let report = json!({
        "days": 7, "scanned": 1, "total": 1,
        "totals": {"input": 12_400, "cachedInput": 0, "cacheWrite": 0, "output": 0, "cost": 0.42, "calls": 3, "unpriced": 0},
        "byHarness": [], "byModel": [], "byDay": [], "top": []
    });
    let fake = server::fake(move |method, path, _| {
        if method == "GET" && path.starts_with("/api/usage") { (200, report.to_string()) } else { (404, json!({"error": "not scripted"}).to_string()) }
    });
    let mut app = with_transport(snapshot("recorded", "One", items(), config(), caps(true, true)), &fake);

    awui_tui::palette::open(&mut app);
    for character in "Usage across chats".chars() {
        app.palette.as_mut().expect("command palette").insert(character);
    }
    awui_tui::palette::accept(&mut app);
    // Usage opens as its work pane since 36a2cc56; the palette closes and the rows move there.
    assert!(app.palette.is_none(), "usage closed the palette");
    let awui_tui::app::WorkPane::Request(pane) = app.work_pane.as_ref().expect("usage work pane") else { panic!("usage is not a request pane") };
    assert_eq!(pane.title, "Usage · last 7 days");
    let usage_text = joined(pane);
    assert!(usage_text.contains("12k tokens"), "{usage_text}");

    awui_tui::palette::open(&mut app);
    for character in "Timing of the last turn".chars() {
        app.palette.as_mut().expect("command palette").insert(character);
    }
    awui_tui::palette::accept(&mut app);
    assert!(app.palette.is_none(), "timing closed the palette");
    let awui_tui::app::WorkPane::Request(pane) = app.work_pane.as_ref().expect("timing work pane") else { panic!("timing is not a request pane") };
    assert_eq!(pane.title, "Timing · message 2");
    assert!(!pane.rows.is_empty(), "timing rows are drawn");

    awui_tui::palette::open(&mut app);
    for character in "Edit the last message".chars() {
        app.palette.as_mut().expect("command palette").insert(character);
    }
    awui_tui::palette::accept(&mut app);
    let palette = app.palette.as_ref().expect("edit sheet");
    assert_eq!((palette.title.as_str(), palette.query.as_str()), ("Edit message 2", "second prompt"));
    assert_eq!(palette.matches().len(), 1);
}
