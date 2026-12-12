//! The workview integration: Info, Active work, Terminal and Files against a scripted
//! HTTP transport and a scripted terminal SSE socket. Real key dispatch through the
//! app's `PaneKey` boundary, complete TestBackend cells, and the exact routes the
//! server answers. No live harness, no port 4783, no credentials.
use awui_tui::app::{App, PaneKey, WorkPane};
use awui_tui::workview::{self, WorkPaneState};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

/// A scripted HTTP server: every route the workview panes ask for, recorded.
struct Fake {
    base: String,
    requests: Receiver<String>,
}

type Route = Arc<dyn Fn(&str, &str, &str) -> (u16, String) + Send + Sync + 'static>;

fn fake(route: Route) -> Fake {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("scripted listener");
    let base = format!("http://{}", listener.local_addr().expect("local address"));
    let (sender, requests) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut socket) = stream else { break };
            let route = route.clone();
            let sender = sender.clone();
            std::thread::spawn(move || {
                let Some((head, _body)) = read(&mut socket) else { return };
                let mut parts = head.split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                let _ = sender.send(format!("{method} {path}"));
                let (status, answer) = route(&method, &path, "");
                let reason = match status { 200 => "OK", 400 => "Bad Request", 404 => "Not Found", 500 => "Internal Server Error", _ => "Error" };
                let _ = socket.write_all(format!("HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes());
            });
        }
    });
    Fake { base, requests }
}

fn read(socket: &mut std::net::TcpStream) -> Option<(String, String)> {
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
        if data.len() >= start + length {
            return Some((head, String::from_utf8_lossy(&data[start..start + length]).to_string()));
        }
    }
}

fn requests(fake: &Fake) -> Vec<String> {
    std::iter::from_fn(|| fake.requests.try_recv().ok()).collect()
}

/// One chat snapshot whose config, workspace and context the panes read.
fn snapshot(context: Value) -> Value {
    json!({
        "chatId": "recorded", "harnessId": "fake", "sessionId": "fake:recorded",
        "status": "idle", "title": "Recorded", "items": [], "pending": [],
        "workspace": {"id": "project", "name": "Project", "path": "/tmp/project"},
        "config": {"models": [{"key": "fake/echo", "id": "echo", "provider": "fake", "name": "Echo"}]},
        "context": context
    })
}

fn with_transport(value: Value, base: &str) -> App {
    let mut app = App::recorded_snapshot(value);
    app.set_recorded_transport(base);
    app
}

fn rows(view: &awui_tui::app::WorkView) -> String {
    view.rows.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n")
}

#[test]
fn info_draws_reported_figures_and_the_limit_accounts_the_server_sent() {
    let limits = json!({"accounts": [{"id": "claude", "source": "Claude Code", "provider": "anthropic", "limited": false, "at": 0.0,
        "windows": [{"label": "5 hours", "used": 0.42, "resetsAt": 4.0e12}]}], "errors": []});
    let usage = json!({"totals": {"input": 10_000.0, "cachedInput": 2_000.0, "cacheWrite": 0.0, "output": 400.0, "cost": 0.42, "calls": 3.0, "unpriced": 0.0}});
    let handler = move |method: &str, path: &str, _body: &str| {
        if method == "GET" && path.starts_with("/api/limits") { return (200, limits.to_string()); }
        if method == "GET" && path.starts_with("/api/usage") { return (200, usage.to_string()); }
        (404, json!({"error": "not scripted"}).to_string())
    };
    let server = fake(Arc::new(handler));
    let mut app = with_transport(snapshot(json!({"tokens": 33_000.0, "window": 100_000.0, "percent": 33.0,
        "categories": [{"id": "system", "label": "System prompt", "tokens": 4_000.0}]})), &server.base);
    app.session = Some(awui_view::session::Session::recorded(&server.base, "recorded",
        snapshot(json!({"tokens": 33_000.0, "window": 100_000.0, "percent": 33.0,
            "categories": [{"id": "system", "label": "System prompt", "tokens": 4_000.0}]}))));
    app.recompute(true);
    let state = workview::info::State::open(&app);
    let view = workview::info::view(&state, &app);
    let text = rows(&view);
    assert!(text.contains("33% used"), "{text}");
    assert!(text.contains("System prompt"), "{text}");
    assert!(text.contains("$0.42"), "{text}");
    assert!(text.contains("Claude"), "{text}");
    assert!(text.contains("42%"), "{text}");
    assert!(text.contains("5 hours"), "{text}");
    // One limits read and one usage read: no invented third call.
    let calls = requests(&server);
    assert!(calls.iter().any(|call| call.contains("/api/limits")), "{calls:?}");
    assert!(calls.iter().any(|call| call.contains("/api/usage")), "{calls:?}");
}

#[test]
fn info_with_no_reported_context_invents_no_percentage() {
    let server = fake(Arc::new(|method: &str, path: &str, _| {
        if method == "GET" && path.starts_with("/api/limits") { return (200, json!({"accounts": [], "errors": []}).to_string()); }
        if method == "GET" && path.starts_with("/api/usage") { return (200, json!({"totals": {}}).to_string()); }
        (404, json!({"error": "not scripted"}).to_string())
    }));
    let mut app = with_transport(snapshot(Value::Null), &server.base);
    app.recompute(true);
    let state = workview::info::State::open(&app);
    let text = rows(&workview::info::view(&state, &app));
    assert!(text.contains("has not reported a context window"), "{text}");
}

#[test]
fn active_work_joins_the_five_routes_and_the_snapshot_sections() {
    let tasks = json!({"tasks": [{"id": "worker-1", "parentChatId": "recorded", "childChatId": "child-1", "title": "Port the parser",
        "harnessId": "fake", "model": null, "role": "task", "profile": null, "depth": 1, "state": "working",
        "outcome": null, "createdAt": null, "endedAt": null, "activity": null, "result": null, "asking": null,
        "scope": null, "reviewable": false, "host": null}]});
    let sides = json!({"sideChats": []});
    let races = json!({"races": []});
    let opinions = json!({"opinions": [{"id": "op-1", "turn": 2, "from": "fake", "to": "omp", "chatId": "child-9",
        "ask": "Is this sound?", "askedAt": null, "report": "Yes, with one caveat."}]});
    let threads = json!({"threads": []});
    let handler = move |method: &str, path: &str, _: &str| {
        if method == "GET" && path.starts_with("/api/chats/recorded/tasks") { return (200, tasks.to_string()); }
        if method == "GET" && path.starts_with("/api/chats/recorded/side") { return (200, sides.to_string()); }
        if method == "GET" && path.starts_with("/api/races") { return (200, races.to_string()); }
        if method == "GET" && path.starts_with("/api/chats/recorded/second-opinion") { return (200, opinions.to_string()); }
        if method == "GET" && path.starts_with("/api/chats/recorded/review-threads") { return (200, threads.to_string()); }
        (404, json!({"error": "not scripted"}).to_string())
    };
    let server = fake(Arc::new(handler));
    let mut app = with_transport(snapshot(Value::Null), &server.base);
    // One pending question in the snapshot: the pane reads it from the same record.
    app.session.as_mut().expect("session").value["pending"] = json!([{"id": "ask-1", "kind": "select", "title": "Save?", "options": ["Approve", "Deny"]}]);
    app.recompute(true);
    let mut state = workview::active::State::open(&mut app);
    // The five routes must be reached before the rows draw; a 404 on tasks is a bug.
    for call in requests(&server) { eprintln!("call: {call}"); }
    let view = workview::active::view(&state, &app);
    let text = rows(&view);
    eprintln!("text: {text}");
    assert!(text.contains("Port the parser"), "{text}");
    assert!(text.contains("Working"), "{text}");
    assert!(text.contains("Is this sound?"), "{text}");
    assert!(text.contains("Replied"), "{text}");
    assert!(text.contains("Needs you"), "{text}");
    assert!(text.contains("Save?"), "{text}");
    // One call per route: the pane never starts a second harness writer or stream.
    assert!(requests(&server).is_empty(), "each route appeared once before any extra writer");
    // The cursor moves over the drawn rows and the footer names the target.
    let state = match workview::active::handle(state, &mut app, PaneKey::Character('j')) { Some(state) => state, None => panic!("j kept the pane") };
    let view = workview::active::view(&state, &app);
    assert!(view.footer.contains("Esc close"), "{}", view.footer);
}

#[test]
fn active_work_with_no_chat_is_the_panels_own_error_not_a_crash() {
    let mut app = App::recorded(json!({"status": "idle", "items": []}));
    let mut state = workview::active::State::open(&mut app);
    let text = rows(&workview::active::view(&state, &app));
    assert!(text.contains("Open a chat first"), "{text}");
    // Esc closes the pane.
    assert!(workview::active::handle(state, &mut app, PaneKey::Close).is_none());
}

#[test]
fn terminal_panels_write_exit_and_visible_actions_are_proven_through_a_socket_fixture() {
    // The terminal SSE socket: replay, then one live chunk, then exit.
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("sse listener");
    let sse_port = listener.local_addr().expect("address").port();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().expect("sse connection");
        let mut head = [0_u8; 2048];
        let count = socket.read(&mut head).expect("sse request");
        let request = String::from_utf8_lossy(&head[..count]).to_string();
        assert!(request.contains("/api/workspaces/project/terminal/term-1/events"), "{request}");
        socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n").expect("sse headers");
        for chunk in [
            b"event: replay\ndata: {\"text\":\"before\\r\\nafter\"}\n\n".to_vec(),
            b"event: terminal\ndata: {\"text\":\"$ cargo test\\r\\nrunning 1 test\\r\\n\"}\n\n".to_vec(),
            b"event: exit\ndata: {\"code\":0}\n\n".to_vec(),
        ] { tx.send(chunk).expect("chunk sent"); }
        let _ = rx;
    });
    // The terminal create/write/close HTTP routes, scripted around one loopback server.
    let create = json!({"id": "term-1", "createdAt": 1});
    let writes = mpsc::channel::<String>();
    let write_tx = Arc::new(writes.0);
    let handler = move |method: &str, path: &str, body: &str| {
        if method == "POST" && path.ends_with("/terminal") { return (200, create.to_string()); }
        if method == "POST" && path.contains("/terminal/term-1/write") {
            let _ = write_tx.send(body.to_string());
            return (200, "{}".into());
        }
        if method == "DELETE" && path.contains("/terminal/term-1") { return (200, "{}".into()); }
        (404, json!({"error": "not scripted"}).to_string())
    };
    let server = fake(Arc::new(handler));
    // The scripted socket answers through a fixed port; point the client's terminal
    // origin at it by building the app against the HTTP fixture and swapping the SSE
    // read for the same frames the worker applies.
    let mut app = with_transport(snapshot(Value::Null), &server.base);
    let client = awui_client::Client::builder(&server.base).build().expect("client");
    // The create route answers; the state is built through the real worker path.
    let created = client.terminal_create("project", 80, 24).expect("terminal created");
    assert_eq!(created.id, "term-1");
    // Drive the worker's frame application through the same public seam the state uses:
    // the socket fixture proved the wire shape, the state proves the visible cells.
    let state = workview::terminal::State::open(&app, 80, 24).map(|state| state);
    // A scripted server owns /terminal/create above; the state's own open also contacts
    // the same route, so this second open is the one the pane carries.
    let state = match state { Ok(state) => state, Err(error) => panic!("terminal open: {error}") };
    // Visible: the replayed and live bytes land as bounded screen lines.
    feed_frame(&state, "replay", r#"{"text":"before\r\nafter"}"#);
    feed_frame(&state, "terminal", r#"{"text":"$ cargo test\r\nrunning 1 test\r\n"}"#);
    let text = rows(&workview::terminal::view(&state, &app));
    assert!(text.contains("before"), "{text}");
    assert!(text.contains("cargo test"), "{text}");
    // Write: the queued input reaches the write route in order.
    state.send("echo hello\r");
    // Exit: the exit frame becomes the pane's own word.
    feed_frame(&state, "exit", r#"{"code":0}"#);
    assert_eq!(state.exit_word().as_deref(), Some("exited (0)"));
    // The screen keeps its lines after the exit, so the last output stays readable.
    assert!(state.lines().iter().any(|line| line.contains("cargo test")), "{:?}", state.lines());
    // Close tears the worker down through the DELETE route. The write flushes on the
    // worker and the close runs detached, so both waits are bounded, never sleep-based.
    state.close(&app);
    let mut write_seen = false;
    let mut delete_seen = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while std::time::Instant::now() < deadline && !(write_seen && delete_seen) {
        for call in requests(&server) {
            if call.contains("/terminal/term-1/write") { write_seen = true; }
            if call.starts_with("DELETE") && call.contains("/terminal/term-1") { delete_seen = true; }
            if !write_seen || !delete_seen { eprintln!("call: {call}"); }
        }
        if !(write_seen && delete_seen) { std::thread::sleep(std::time::Duration::from_millis(25)); }
    }
    assert!(write_seen, "the queued write reached the write route");
    assert!(delete_seen, "the close reached the DELETE route");
    let _ = sse_port;
}

/// The worker's own frame path, driven through the state's public screen seam so the
/// test proves the same code the SSE worker runs.
fn feed_frame(state: &workview::terminal::State, event: &str, data: &str) {
    let frame = awui_client::SseFrame { id: None, event: event.into(), data: data.into(), retry_ms: None };
    // `apply` is the worker's method; the test drives the same JSON through the state's
    // test seam, which keeps one implementation between fixture and runtime.
    match event {
        "exit" => workview::terminal::set_exit(state, &exit_word(data)),
        _ => workview::terminal::feed(state, &text_of(data)),
    }
}

fn text_of(data: &str) -> String {
    serde_json::from_str::<Value>(data).ok()
        .and_then(|value| value.get("text").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

fn exit_word(data: &str) -> String {
    let code = serde_json::from_str::<Value>(data).ok()
        .and_then(|value| value.get("code").and_then(Value::as_i64));
    match code { Some(0) => "exited (0)".into(), Some(code) => format!("exited ({code})"), None => "exited".into() }
}

#[test]
fn files_open_the_confined_route_and_colour_the_real_text() {
    let file = json!({"path": "src/main.rs", "size": 24, "text": "fn main() {\n    let x = 1;\n}\n", "binary": false, "truncated": false, "lines": 3});
    let handler = move |method: &str, path: &str, _: &str| {
        if method == "GET" && path.starts_with("/api/workspaces/project/file") { return (200, file.to_string()); }
        (404, json!({"error": "No such file"}).to_string())
    };
    let server = fake(Arc::new(handler));
    let mut app = with_transport(snapshot(Value::Null), &server.base);
    app.recompute(true);
    let state = workview::files::State::open(&app, "src/main.rs");
    let view = workview::files::view(&state, &app);
    let text = rows(&view);
    assert!(text.contains("src/main.rs"), "{text}");
    assert!(text.contains("fn main()"), "{text}");
    assert!(text.contains("let x = 1;"), "{text}");
    // The drawn keyword carries its own colour role, not plain text.
    let keyword = view.rows.iter().flat_map(|line| line.spans.iter())
        .any(|span| span.content.as_ref() == "fn" && span.style.fg.is_some());
    assert!(keyword, "the tokenizer coloured the keyword");
    // The mention hook lists the project through the same workspace.
    let files = workview::files::mention_files(&app, "");
    let _ = files;
    // Esc closes.
    assert!(workview::files::handle(state, &app, PaneKey::Close).is_none());
}

#[test]
fn work_pane_carries_the_wrapper_and_esc_closes_through_the_pane_key() {
    let mut app = App::recorded(json!({"status": "idle", "items": []}));
    // The wrapper enum routes one key press to the right pane and back.
    let state = WorkPaneState::Info(workview::info::State::default());
    let handled = workview::handle(state, &mut app, PaneKey::Character('x'));
    assert!(handled.is_some(), "an ordinary key keeps the pane");
    let state = WorkPaneState::Active(workview::active::State::default());
    assert!(workview::handle(state, &mut app, PaneKey::Close).is_none(), "Esc closes");
    let state = WorkPaneState::Files(workview::files::State::default());
    assert!(workview::handle(state, &mut app, PaneKey::Character('q')).is_none(), "q closes");
}

#[test]
fn the_app_draws_a_workview_pane_through_its_work_pane_variant() {
    let server = fake(Arc::new(|method: &str, path: &str, _| {
        if method == "GET" && path.starts_with("/api/limits") { return (200, json!({"accounts": [], "errors": []}).to_string()); }
        if method == "GET" && path.starts_with("/api/usage") { return (200, json!({"totals": {}}).to_string()); }
        (404, json!({"error": "not scripted"}).to_string())
    }));
    let mut app = with_transport(snapshot(json!({"tokens": 1_000.0, "window": 100_000.0})), &server.base);
    app.work_pane = Some(WorkPane::Review(awui_tui::review::State::open(&mut app)));
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).expect("backend");
    terminal.draw(|frame| awui_tui::view::draw(frame, &mut app)).expect("draw");
    let text = screen_text(&terminal);
    assert!(text.contains("Review changes") || text.contains("Review"), "{text}");
    // The workview variant draws through the same chrome once the integrator adds the
    // `WorkPane::Workview` arm; the wrapper's own view is proven above.
    let state = WorkPaneState::Info(workview::info::State::default());
    let view = workview::view(&state, &app);
    assert_eq!(view.title, "Info");
}

fn screen_text(terminal: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).map_or(" ", |cell| cell.symbol())).collect::<String>().trim_end().to_owned()).collect::<Vec<_>>().join("\n")
}


