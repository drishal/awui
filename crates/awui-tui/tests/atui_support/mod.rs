//! Shared atui scenario driver: real key dispatch and complete TestBackend cells.
//! The `atui_*.rs` binaries each include this private module; Rust runs each in its own process.
#![allow(dead_code)]

use awui_tui::app::App;
use awui_tui::shot::{Scene, draw, prepare};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

pub struct Ui {
    pub app: App,
    pub terminal: Terminal<TestBackend>,
}

pub fn mount_scene(scene: Scene) -> Ui {
    let app = awui_tui::shot::app(scene, false).expect("recorded app");
    // test App defaults to the original comfortable reading column.
    mount(app, 160, 50)
}

pub fn mount(mut app: App, width: u16, height: u16) -> Ui {
    prepare(&mut app, width, height).expect("size fixture");

    app.chat_width = Some(awui_view::chat_width::ChatWidth::Comfortable);
    let terminal = draw(&mut app, width, height).expect("draw initial frame");
    Ui { app, terminal }
}

pub fn resize(ui: &mut Ui, width: u16, height: u16) {
    ui.terminal = draw(&mut ui.app, width, height).expect("draw resized frame");
}

impl Ui {
    pub fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        let event = KeyEvent::new(code, modifiers);
        let viewport = self.app.viewport.1 as usize;
        if self.app.pane.is_some() && awui_tui::panes::handle_key(&mut self.app, &event, viewport) {
            self.app.recompute(false);
            return;
        }
        if awui_tui::handle_key(&mut self.app, &event, viewport) {
            self.app.recompute(false);
            return;
        }
        let character = match code { KeyCode::Char(character) => Some(character), _ => None };
        let decision = awui_tui::input::decide(self.app.key_state(), &awui_tui::key_name(&event), character, modifiers.contains(KeyModifiers::CONTROL), self.app.status().working);
        self.app.focus = decision.focus;
        self.app.action(decision.action, viewport);
        self.app.recompute(false);
    }

    pub fn press(&mut self, code: KeyCode) { self.key(code, KeyModifiers::NONE); }
    pub fn ctrl(&mut self, character: char) { self.key(KeyCode::Char(character), KeyModifiers::CONTROL); }
    pub fn alt(&mut self, character: char) { self.key(KeyCode::Char(character), KeyModifiers::ALT); }
    pub fn leader(&mut self, character: char) { self.ctrl('x'); self.press(KeyCode::Char(character)); }
    pub fn shift_tab(&mut self) { self.key(KeyCode::BackTab, KeyModifiers::SHIFT); }
    pub fn esc(&mut self) { self.press(KeyCode::Esc); }
    pub fn enter(&mut self) { self.press(KeyCode::Enter); }
    pub fn ty(&mut self, text: &str) {
        // Key events, rather than direct mutation, cover overlay routing and vim INSERT.
        for character in text.chars() { self.press(KeyCode::Char(character)); }
    }
    pub fn palette(&mut self, query: &str) { self.ctrl('k'); self.ty(query); }
    pub fn find(&mut self, query: &str) { self.ctrl('s'); self.ty(query); }
    pub fn paste(&mut self, text: &str) {
        // A bracketed paste enters the prompt verbatim, without turning shortcuts into second presses.
        self.app.action(awui_tui::input::Action::Paste(text.into()), self.app.viewport.1 as usize);
        self.app.recompute(false);
    }

    pub fn draw(&mut self) {
        let size = self.terminal.backend().buffer().area;
        self.terminal = draw(&mut self.app, size.width, size.height).expect("draw frame");
    }

    pub fn text(&mut self) -> String {
        self.draw();
        let buffer = self.terminal.backend().buffer();
        (0..buffer.area.height).map(|y| (0..buffer.area.width).map(|x| buffer.cell((x, y)).map_or(" ", |cell| cell.symbol())).collect::<String>().trim_end().to_owned()).collect::<Vec<_>>().join("\n")
    }

    pub fn rows(&mut self) -> Vec<String> { self.text().lines().map(str::to_owned).collect() }

    pub fn row(&mut self, fragment: &str) -> String {
        self.rows().into_iter().find(|row| row.contains(fragment)).unwrap_or_else(|| panic!("no row contains {fragment:?}:\n{}", self.text()))
    }

    pub fn has(&mut self, fragment: &str) -> bool { self.text().contains(fragment) }
    pub fn show(&mut self, fragment: &str) -> String { let text = self.text(); assert!(text.contains(fragment), "missing {fragment:?}:\n{text}"); text }
}

pub fn recorded(value: serde_json::Value) -> App { App::recorded(value) }

pub fn plain(prompt: &str, answer: &str) -> serde_json::Value {
    serde_json::json!({
        "title": prompt, "status": "idle", "items": [
            {"kind":"user", "id":"user-1", "text":prompt, "at":1},
            {"kind":"assistant", "id":"assistant-1", "text":answer, "thinking":"Considering: the answer", "streaming":false, "at":2},
        ],
        "config": {"model":"fake/echo", "thinkingLevel":"low", "permissionMode":"default", "models":[{"key":"fake/echo","name":"Fake Echo"},{"key":"fake/slow","name":"Fake Slow"}], "thinkingLevels":["low","high"], "permissionModes":[{"id":"default","label":"Ask first"}]},
        "workspace":{"id":"project","name":"Project","path":"/tmp/project"},
        "context":{"tokens":1000,"window":100000,"percent":1}
    })
}

pub fn no_session(value: serde_json::Value) -> App {
    let mut app = App::new("http://127.0.0.1:9".into(), awui_client::Client::new("http://127.0.0.1:9").expect("fixture client"), serde_json::from_value(serde_json::json!({})).expect("empty sessions overview"), awui_tui::shot::theme(false), String::new());
    app.folded = Some(awui_view::fold::fold(&value));
    app
}

/// Serve selected GET documents, record mutation requests and answer without an SSE stream.
pub fn snapshot_transport(app: &mut App, settings: serde_json::Value) -> std::sync::mpsc::Receiver<String> {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("fixture transport listener");
    let base = format!("http://{}", listener.local_addr().expect("local address"));
    let (sender, receiver) = std::sync::mpsc::channel();
    let client = awui_client::Client::new(&base).expect("fixture client");
    app.base = base.clone();
    app.client = client.clone();
    app.set_recorded_transport(&base);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut socket) = stream else { break };
            let mut data = [0u8;32768];
            let count = match socket.read(&mut data) { Ok(count) => count, Err(_) => break };
            let request = String::from_utf8_lossy(&data[..count]).to_string();
            sender.send(request.clone()).expect("request capture");
            let path = request.split_whitespace().nth(1).unwrap_or("");
            let body = if path == "/api/settings" && request.starts_with("GET") { settings.to_string() } else if let Some(patch) = request.split("\r\n\r\n").nth(1) {
                let mut value: serde_json::Value = serde_json::from_str(patch).expect("settings patch");
                value["values"] = settings.clone();
                value["values"]["chatWidth"] = value.pointer("/chatWidth").cloned().unwrap_or(serde_json::Value::Null);
                value.to_string()
            } else { "{}".into() };
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).as_bytes()).expect("fixture response");
        }
    });
    receiver
}

pub fn replace_items(app: &mut App, items: serde_json::Value) {
    if let Some(session) = &mut app.session { session.value["items"] = items; }
    app.recompute(true);
}
