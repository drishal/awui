//! The typed request editors are driven through their real PaneKey boundary and the real
//! session client. These local fixtures assert actual HTTP bodies, not a fabricated settled UI.
use awui_tui::app::{App, PaneKey};
use awui_tui::request_answer::{handle, view, State};
use awui_view::interaction_form::{native_form_data, FormControl};
use awui_view::model::{Request, RequestKind};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver};

struct Sent {
    method: String,
    path: String,
    body: String,
}
struct Fake {
    base: String,
    requests: Receiver<Sent>,
}

fn fake() -> Fake {
    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("scripted listener");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    let (sender, requests) = mpsc::channel();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let Ok(mut socket) = socket else { break };
            let sender = sender.clone();
            std::thread::spawn(move || {
                let Some((head, body)) = read_http(&mut socket) else {
                    return;
                };
                let mut parts = head.split_whitespace();
                let method = parts.next().unwrap_or_default().to_string();
                let path = parts.next().unwrap_or_default().to_string();
                let _ = sender.send(Sent { method, path, body });
                let response = json!({"outcome":"answered"}).to_string();
                let _ = socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).as_bytes());
            });
        }
    });
    Fake { base, requests }
}

fn read_http(socket: &mut TcpStream) -> Option<(String, String)> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let count = socket.read(&mut buffer).ok()?;
        if count == 0 {
            return None;
        }
        data.extend_from_slice(&buffer[..count]);
        let end = data.windows(4).position(|window| window == b"\r\n\r\n")?;
        let head = String::from_utf8_lossy(&data[..end]).to_string();
        let length = head
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .and_then(|value| value.trim().parse::<usize>().ok())
            })
            .unwrap_or(0);
        let start = end + 4;
        if data.len() >= start + length {
            return Some((
                head,
                String::from_utf8_lossy(&data[start..start + length]).to_string(),
            ));
        }
    }
}

fn make_request(kind: RequestKind) -> Request {
    Request {
        id: "req-1".into(),
        kind,
        title: "Answer the request".into(),
        detail: String::new(),
        subject: "Question subject".into(),
        waited: 0,
        details: Vec::new(),
        prefill: String::new(),
        placeholder: "optional text".into(),
        expires_at: None,
    }
}

fn app(server: &Fake, request: &Request) -> App {
    let kind = match request.kind {
        RequestKind::Approval => "confirm",
        RequestKind::Question { .. } => "select",
        RequestKind::Text { .. } => "input",
        RequestKind::Editor => "editor",
        RequestKind::Form => "form",
    };
    let value = json!({
        "chatId":"recorded", "harnessId":"fake", "sessionId":"fake:recorded", "status":"running", "title":"Question",
        "workspace":{"id":"project","name":"Project","path":"/tmp/project"}, "items":[],
        "pending":[{"id":request.id,"kind":kind,"title":request.title,"message":request.subject}]
    });
    let mut app = App::recorded_snapshot(value);
    app.set_recorded_transport(&server.base);
    app
}

fn pressed(state: State, app: &mut App, key: PaneKey) -> State {
    handle(state, app, key).expect("editor should remain open for local input")
}

fn typed(mut state: State, app: &mut App, text: &str) -> State {
    for ch in text.chars() {
        state = pressed(
            state,
            app,
            if ch == ' ' {
                PaneKey::Space
            } else {
                PaneKey::Character(ch)
            },
        );
    }
    state
}

fn sent(server: &Fake) -> Value {
    let sent = server
        .requests
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("one POST answer");
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.path, "/api/chats/recorded/requests/req-1");
    serde_json::from_str(&sent.body).expect("valid HTTP JSON answer")
}

fn select_field(mut state: State, app: &mut App, name: &str) -> State {
    for _ in 0..20 {
        let selected = state.form.controls.get(state.selected);
        if match selected {
            Some(FormControl::Field { name: actual, .. }) if actual == name => true,
            Some(FormControl::Select { name: actual, .. }) if actual == name => true,
            _ => false,
        } {
            return state;
        }
        state = pressed(state, app, PaneKey::Move(1));
    }
    panic!("cannot select {name}")
}
fn submit_control(mut state: State, app: &mut App) -> State {
    let last = state.form.controls.len();
    if state.selected < last {
        let delta = (last - state.selected) as i32;
        state = pressed(state, app, PaneKey::Move(delta));
    }
    state
}

fn rows(state: &State, app: &App) -> String {
    view(state, app)
        .rows
        .iter()
        .map(|row| {
            row.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn text_input_and_secret_input_post_exactly_one_input_answer() {
    let server = fake();
    for secret in [false, true] {
        let mut request = make_request(RequestKind::Text { secret });
        request.prefill = "secret-prefill-must-not-be-replayed".into();
        let mut app = app(&server, &request);
        let mut state = State::open(&request).expect("input editor");
        assert_eq!(
            state.text.text.is_empty(),
            secret,
            "only a secret's prefill cannot be displayed"
        );
        if secret {
            assert!(!rows(&state, &app).contains("secret-prefill-must-not-be-replayed"));
        }
        state = typed(state, &mut app, "hé");
        let text = rows(&state, &app);
        if secret {
            assert!(text.contains("**") && !text.contains("hé"), "{text}");
        }
        assert!(
            handle(state, &mut app, PaneKey::Activate).is_none(),
            "accepted by local fixture"
        );
        assert_eq!(
            sent(&server),
            json!({"answer":{"kind":"input","value":if secret {"hé"} else {"hésecret-prefill-must-not-be-replayed"}}})
        );
        let record = app.session.as_ref().expect("chat").value.to_string();
        assert!(!record.contains("secret-prefill-must-not-be-replayed"));
    }
    assert!(server.requests.try_recv().is_err(), "no duplicate answer");
}

#[test]
fn editor_shift_enter_path_retains_utf8_and_newlines_in_one_answer() {
    let server = fake();
    let request = make_request(RequestKind::Editor);
    let mut app = app(&server, &request);
    let mut state = State::open(&request).expect("editor");
    state = typed(state, &mut app, "first 中");
    state = pressed(state, &mut app, PaneKey::Character('\n'));
    state = typed(state, &mut app, "second");
    assert_eq!(state.text.text, "first 中\nsecond");
    assert!(handle(state, &mut app, PaneKey::Activate).is_none());
    assert_eq!(
        sent(&server),
        json!({"answer":{"kind":"editor","value":"first 中\nsecond"}})
    );
}

const FORM: &str = r#"<form><p>Choose evidence.</p>
<fieldset><legend>Safe to delete</legend>
<label><input type='checkbox' name='flags' value='mirai' checked> Mirai</label>
<label><input type='checkbox' name='flags' value='bonsai' checked> Bonsai</label>
<label><input type='checkbox' name='flags' value='later'> Later</label></fieldset>
<label>Delivery <input type='radio' name='delivery' value='now' checked> Now</label>
<label><input type='radio' name='delivery' value='later'> Later</label>
<label>Notes <input name='notes' placeholder='Optional'></label>
<label>Count <input name='count' type='number' min='1' max='10' value='2'></label>
<label>Empty count <input name='empty_count' type='number' min='1'></label>
<label>Mode <select name='mode'><option>slow</option><option>fast</option></select></label>
</form>"#;

fn form_request() -> Request {
    let mut request = make_request(RequestKind::Form);
    request.detail = json!({"html":FORM}).to_string();
    request
}

#[test]
fn native_form_posts_group_arrays_number_select_and_optional_empty() {
    let server = fake();
    let request = form_request();
    let mut app = app(&server, &request);
    let mut state = State::open(&request).expect("form");
    state = pressed(state, &mut app, PaneKey::Right);
    state = pressed(state, &mut app, PaneKey::Space);
    state = pressed(state, &mut app, PaneKey::Move(1));
    state = pressed(state, &mut app, PaneKey::Right);
    state = select_field(state, &mut app, "count");
    state = pressed(state, &mut app, PaneKey::NextPage(-1));
    state = pressed(state, &mut app, PaneKey::Delete);
    state = typed(state, &mut app, "0");
    state = handle(state, &mut app, PaneKey::Activate).expect("zero violates the one-minimum");
    assert!(app.notice.contains("allowed range"), "{}", app.notice);
    assert!(server.requests.try_recv().is_err());
    state = pressed(state, &mut app, PaneKey::Backspace);
    state = typed(state, &mut app, "20");
    state = handle(state, &mut app, PaneKey::Activate).expect("twenty violates the ten-maximum");
    assert!(server.requests.try_recv().is_err());
    state = pressed(state, &mut app, PaneKey::Backspace);
    state = pressed(state, &mut app, PaneKey::Backspace);
    state = typed(state, &mut app, "5");
    assert_eq!(native_form_data(&state.form)["count"], json!(5.0));
    state = select_field(state, &mut app, "mode");
    state = pressed(state, &mut app, PaneKey::Right);
    state = submit_control(state, &mut app);
    let visible = rows(&state, &app);
    assert!(
        visible.contains("Later") && visible.contains("(•)"),
        "{visible}"
    );
    assert!(visible.contains("[ ] Bonsai"), "{visible}");
    assert!(
        handle(state, &mut app, PaneKey::Activate).is_none(),
        "{}",
        app.notice
    );
    assert_eq!(
        sent(&server),
        json!({"answer":{"kind":"form","data":{"flags":["mirai"],"delivery":"later","notes":"","count":5.0,"empty_count":"","mode":"fast"}}})
    );
}

#[test]
fn form_min_max_invalid_number_and_missing_payload_cannot_submit() {
    let server = fake();
    let mut request = make_request(RequestKind::Form);
    request.detail = json!({"html":"<form><label>Count <input type='number' name='count' value='2' min='1' max='10'></label><input name='optional' type='number' min='1'></form>"}).to_string();
    let mut app = app(&server, &request);
    for (value, error) in [
        ("20", "allowed range"),
        ("0", "allowed range"),
        ("NaN", "finite number"),
    ] {
        let mut state = State::open(&request).expect("number form");
        state = typed(state, &mut app, value);
        state = handle(state, &mut app, PaneKey::Activate).expect("invalid input retains editing");
        assert!(app.notice.contains(error), "value {value}: {}", app.notice);
        assert!(server.requests.try_recv().is_err(), "invalid {value} sent");
    }
    for detail in ["", "not json", "{}", r#"{"html":"<form></form>"}"#] {
        let mut malformed = make_request(RequestKind::Form);
        malformed.detail = detail.to_string();
        assert!(
            State::open(&malformed).is_none(),
            "missing form data must fail closed: {detail}"
        );
    }
}

#[test]
fn html_password_inputs_have_no_rendered_or_replayed_prefill() {
    let server = fake();
    let mut request = make_request(RequestKind::Form);
    request.detail = json!({"html":"<form><label>Password <input type='password' name='passphrase' value='not-rendered'></label><input name='count' type='number' min='0'></form>"}).to_string();
    let mut app = app(&server, &request);
    let mut state = State::open(&request).expect("password form");
    assert!(!rows(&state, &app).contains("not-rendered"));
    state = typed(state, &mut app, "secret");
    assert!(!rows(&state, &app).contains("secret"));
    assert!(rows(&state, &app).contains("******"));
    state = pressed(state, &mut app, PaneKey::Move(2));
    assert!(
        handle(state, &mut app, PaneKey::Activate).is_none(),
        "password form submit: {}",
        app.notice
    );
    assert_eq!(
        sent(&server),
        json!({"answer":{"kind":"form","data":{"passphrase":"secret","count":""}}})
    );
}

#[test]
fn approval_and_question_denial_reason_ride_as_denial_reason() {
    let server = fake();
    for kind in [
        RequestKind::Approval,
        RequestKind::Question {
            choices: vec!["Approve".into(), "Deny".into()],
        },
    ] {
        let request = make_request(kind);
        let mut app = app(&server, &request);
        let mut state = State::denying(&request);
        state = typed(state, &mut app, " a note ");
        assert!(handle(state, &mut app, PaneKey::Activate).is_none());
        let body = sent(&server);
        assert_eq!(body["denialReason"], "a note");
        if matches!(request.kind, RequestKind::Approval) {
            assert_eq!(body["answer"], json!({"kind":"confirm","confirmed":false}));
        } else {
            assert_eq!(body["answer"], json!({"kind":"select","value":"Deny"}));
        }
    }
    for kind in [
        RequestKind::Text { secret: true },
        RequestKind::Editor,
        RequestKind::Form,
    ] {
        let mut request = make_request(kind);
        request.detail =
            json!({"html":"<form><input name='answer' value='still-a-form'></form>"}).to_string();
        let mut app = app(&server, &request);
        assert!(handle(State::denying(&request), &mut app, PaneKey::Activate).is_some());
        assert!(!app.notice.is_empty());
    }
    assert!(
        server.requests.try_recv().is_err(),
        "an unsupported typed denial has no API accident"
    );
}

#[test]
fn empty_selects_clear_and_narrow_questions_do_not_double_send() {
    let mut form = make_request(RequestKind::Form);
    form.detail = json!({"html":"<form><select name='first'><option>a</option><option selected>b</option></select></form>"}).to_string();
    let mut app = App::recorded(json!({}));
    let mut state = State::open(&form).expect("form");
    let FormControl::Select {
        selected, options, ..
    } = &mut state.form.controls[0]
    else {
        panic!("select")
    };
    selected.clear();
    options.clear();
    state = pressed(state, &mut app, PaneKey::Right);
    assert_eq!(native_form_data(&state.form)["first"], json!(""));
    assert!(State::open(&make_request(RequestKind::Approval)).is_none());
    assert!(State::open(&make_request(RequestKind::Question {
        choices: vec!["yes".into()]
    }))
    .is_none());
    let state = State::open(&make_request(RequestKind::Text { secret: false })).expect("text");
    assert_eq!(
        pressed(state, &mut app, PaneKey::Character('q')).text.text,
        "q"
    );
}
