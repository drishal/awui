//! The first-run screens driven by their own controls against a loopback stand-in for the setup routes: what each
//! press asks the server, what "Open awui" saves, and the ways out. Every state names its server, so nothing here can
//! reach a real one.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::Runtime;
use serde_json::{Value, json};

use crate::State;

#[derive(Default)]
struct Served {
    /// "METHOD path" and body of every request but the window's unrelated reads.
    asked: Vec<(String, Value)>,
    codex_sign_in: &'static str,
    omp_runs: bool,
}

type Shared = Arc<Mutex<Served>>;

fn harness(id: &str, name: &str, available: bool) -> Value {
    json!({"id": id, "displayName": name, "accent": "accent", "available": available, "version": if available { json!("1.0.0") } else { Value::Null }, "reason": if available { Value::Null } else { json!("it would not start") }, "capabilities": {}})
}

/// The setup routes of a new install; anything else is a plain 404, as the tests say nothing about it.
fn server() -> (String, Shared) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let served: Shared = Arc::new(Mutex::new(Served { codex_sign_in: "out", ..Served::default() }));
    let state = served.clone();
    std::thread::spawn(move || while let Ok((mut socket, _)) = listener.accept() {
        let request = crate::tests::request(&mut socket);
        let line: Vec<&str> = request.lines().next().unwrap_or("").split(' ').collect();
        let (method, path) = (line[0], line[1].split('?').next().unwrap());
        let body: Value = request.split("\r\n\r\n").nth(1).and_then(|body| serde_json::from_str(body).ok()).unwrap_or(Value::Null);
        let mut served = state.lock().unwrap();
        let known = path.starts_with("/api/setup") || path == "/api/settings" && method == "PUT" || path.ends_with("/check") || path == "/api/bootstrap";
        if known && method != "GET" { served.asked.push((format!("{method} {path}"), body.clone())); }
        match (method, path) {
            ("POST", "/api/setup/agents/codex/sign-in") => served.codex_sign_in = "waiting",
            ("DELETE", "/api/setup/agents/codex/sign-in") => served.codex_sign_in = "out",
            ("POST", "/api/harnesses/omp/check") => served.omp_runs = true,
            _ => {}
        }
        let omp = harness("omp", "omp", served.omp_runs);
        let answer = match path {
            "/api/bootstrap" => json!({"version": "0", "build": "b", "auth": {"mode": "local", "username": null, "remoteEnabled": false}, "harnesses": [harness("claude", "Claude Code", true), harness("codex", "Codex", true), omp]}),
            "/api/settings" => {
                let mut saved: Value = serde_json::from_str(crate::settings_ui::SAMPLE_SETTINGS).unwrap();
                for (name, value) in body.as_object().unwrap() { saved["values"][name] = value.clone(); }
                saved
            }
            "/api/harnesses/omp/check" => omp,
            _ => json!({"pending": true, "agents": {"claude": {"installed": true, "signIn": "in"}, "codex": {"installed": true, "signIn": served.codex_sign_in}, "omp": {"installed": true}}}),
        }.to_string();
        drop(served);
        let (status, answer) = if known { ("200 OK", answer) } else { ("404 Not Found", json!({"error": "not this test's route", "code": "fixture"}).to_string()) };
        use std::io::Write;
        let _ = write!(socket, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
    });
    (base, served)
}

fn started(again: bool) -> (Runtime<State>, Shared) {
    let (base, served) = server();
    let mut s = State::new();
    s.settings_kicked = true;
    s.base = Some(base);
    let harnesses = vec![serde_json::from_value(harness("claude", "Claude Code", true)).unwrap(), serde_json::from_value(harness("codex", "Codex", true)).unwrap(), serde_json::from_value(harness("omp", "omp", false)).unwrap()];
    crate::setup_ui::open(&mut s, harnesses, again);
    let mut rt = Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(crate::poll);
    until(&mut rt, |rt| drawn(rt, "setup-agent-omp"));
    (rt, served)
}

fn drawn(rt: &Runtime<State>, key: &str) -> bool { rt.elements().iter().any(|e| e.key.as_deref() == Some(key)) }

/// One frame later than the last: a clock that went back would leave every exit half done.
fn step(rt: &mut Runtime<State>) {
    thread_local!(static FRAMES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    let frame = FRAMES.replace(FRAMES.get() + 1);
    rt.frame(f64::from(frame) / 60.0);
}

fn until(rt: &mut Runtime<State>, ready: impl Fn(&Runtime<State>) -> bool) {
    for _ in 0..1000 {
        step(rt);
        if ready(rt) { return; }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the screen never got there");
}

fn press(rt: &mut Runtime<State>, key: &str) { rt.click(key); step(rt); }

fn asked(served: &Shared, what: &str) -> Option<Value> { served.lock().unwrap().asked.iter().find(|(line, _)| line == what).map(|(_, body)| body.clone()) }

#[test]
fn the_answers_are_saved_together_and_the_window_takes_them() {
    let (mut rt, served) = started(false);
    rt.update(|s, _| { s.prefs.set_flag("unifiedSessions", false); });
    press(&mut rt, "setup-codex-switch");
    // The last agent that can start stays on.
    press(&mut rt, "setup-claude-switch");
    press(&mut rt, "setup-continue");
    until(&mut rt, |rt| drawn(rt, "setup-by-agent") && !drawn(rt, "setup-agent-claude"));
    press(&mut rt, "setup-inbox");
    press(&mut rt, "setup-theme-light");
    assert!(asked(&served, "PUT /api/settings").is_none(), "nothing is saved before the last press");
    press(&mut rt, "setup-open");
    until(&mut rt, |rt| !rt.state.setup.open);
    assert_eq!(asked(&served, "PUT /api/settings").unwrap(), json!({"harnessesOff": ["codex"], "sidebarLayout": "inbox", "theme": "light"}));
    assert_eq!(asked(&served, "POST /api/setup").unwrap(), json!({"status": "completed"}));
    assert!(rt.state.inbox_by_default);
}

#[test]
fn a_sign_in_waits_on_the_server_and_can_be_cancelled() {
    let (mut rt, served) = started(false);
    press(&mut rt, "setup-codex-sign-in");
    until(&mut rt, |rt| drawn(rt, "setup-codex-cancel"));
    assert!(asked(&served, "POST /api/setup/agents/codex/sign-in").is_some());
    press(&mut rt, "setup-codex-cancel");
    until(&mut rt, |rt| drawn(rt, "setup-codex-sign-in"));
    // A login that finishes in the browser is noticed without a press.
    press(&mut rt, "setup-codex-sign-in");
    until(&mut rt, |rt| drawn(rt, "setup-codex-cancel"));
    served.lock().unwrap().codex_sign_in = "in";
    until(&mut rt, |rt| !drawn(rt, "setup-codex-cancel"));
    assert!(!drawn(&rt, "setup-codex-sign-in"), "signed in: nothing left to press but the switch");
}

#[test]
fn an_agent_that_would_not_start_is_tried_again() {
    let (mut rt, served) = started(false);
    assert!(!drawn(&rt, "setup-omp-switch"));
    press(&mut rt, "setup-omp-retry");
    until(&mut rt, |rt| drawn(rt, "setup-omp-switch"));
    assert!(asked(&served, "POST /api/harnesses/omp/check").is_some());
}

#[test]
fn a_first_run_is_left_by_skip_only_and_a_second_one_by_escape_too() {
    let escape = || rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() };
    let (mut rt, served) = started(false);
    rt.key(escape());
    step(&mut rt);
    assert!(rt.state.setup.open, "no way out of a first run by accident");
    press(&mut rt, "setup-skip");
    assert!(!rt.state.setup.open);
    until(&mut rt, |_| asked(&served, "POST /api/setup").is_some());
    assert_eq!(asked(&served, "POST /api/setup").unwrap(), json!({"status": "skipped"}));
    assert!(asked(&served, "PUT /api/settings").is_none());

    let (mut rt, served) = started(true);
    rt.key(escape());
    step(&mut rt);
    assert!(!rt.state.setup.open);
    std::thread::sleep(Duration::from_millis(50));
    assert!(served.lock().unwrap().asked.is_empty(), "looking again and leaving changes nothing");
}

#[test]
fn a_phone_width_gives_a_waiting_sign_in_a_line_of_its_own() {
    let at = |width: f32| {
        let mut s = State::new();
        s.base = Some("http://127.0.0.1:1".into());
        crate::setup_ui::scene(&mut s, false, false);
        let mut rt = Runtime::new(s, crate::view, (width, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let y = |key: &str| rt.elements().iter().find(|e| e.key.as_deref() == Some(key)).unwrap().rect;
        (y("setup-codex-cancel"), y("setup-codex-switch"))
    };
    let (cancel, switch) = at(1280.0);
    assert!(cancel[1] < switch[1] + switch[3], "beside the switch: {cancel:?} {switch:?}");
    let (cancel, switch) = at(420.0);
    assert!(cancel[1] > switch[1] + switch[3], "under the words: {cancel:?} {switch:?}");
}
