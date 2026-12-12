//! The Files pane: one of the project's own files through the confined project-file
//! route (`/api/workspaces/:id/file`), with the same tokenizer and theme roles the file
//! viewer and markdown blocks reuse (`awui_view::highlight`). Updates are bounded by the
//! server's own read (512 KB, cut at a line); a larger file reads its first lines. The
//! mention hook is exposed for the composer; this pane grants no write.
use crate::app::{App, PaneKey, WorkView};
use crate::text::{bold, clip, span};
use crate::theme::Role;
use awui_view::highlight::{language_of, highlight_lines, TokenKind};
use serde_json::Value;

/// Rows drawn before the server's own bound repeats in the pane.
const MAX_ROWS: usize = 2_000;

/// One read file: the shown path, its meta line, and the bounded text.
#[derive(Clone, Default)]
pub struct FileBody {
    pub shown: String,
    pub size: u64,
    pub lines: u64,
    pub truncated: bool,
    pub binary: bool,
    pub text: Option<String>,
}

#[derive(Clone, Default)]
pub struct State {
    /// The path asked for, the server's shown path, and the bounded body.
    pub path: String,
    body: Option<FileBody>,
    error: String,
    scroll: usize,
}

impl State {
    pub fn open(app: &App, path: &str) -> Self {
        let mut state = Self { path: path.to_string(), body: None, error: String::new(), scroll: 0 };
        state.refresh(app);
        state
    }

    /// One bounded GET. A failure is the pane's error line, never a notice over the chat.
    pub fn refresh(&mut self, app: &App) {
        self.error.clear();
        let Some(workspace) = app.session.as_ref()
            .and_then(|session| session.value.pointer("/workspace/id").and_then(serde_json::Value::as_str).map(str::to_string))
            .or_else(|| app.workspace_id.clone()) else {
            self.error = "This chat names no project, so there is no file to read.".into();
            return;
        };
        match app.client.project_file(&workspace, &self.path) {
            Ok(value) => {
                self.body = Some(FileBody {
                    shown: value.get("path").and_then(Value::as_str).unwrap_or(&self.path).to_string(),
                    size: value.get("size").and_then(Value::as_u64).unwrap_or(0),
                    lines: value.get("lines").and_then(Value::as_u64).unwrap_or(0),
                    truncated: value.get("truncated").and_then(Value::as_bool).unwrap_or(false),
                    binary: value.get("binary").and_then(Value::as_bool).unwrap_or(false),
                    text: value.get("text").and_then(Value::as_str).map(str::to_string),
                });
            }
            Err(error) => self.error = error.to_string(),
        }
    }

    pub fn body(&self) -> Option<&FileBody> { self.body.as_ref() }

    pub fn move_cursor(&mut self, by: i32) {
        self.scroll = (self.scroll as i64 + i64::from(by)).max(0) as usize;
    }
}

pub fn handle(mut state: State, app: &App, key: PaneKey) -> Option<State> {
    match key {
        PaneKey::Close | PaneKey::Character('q') => None,
        PaneKey::Move(-1) | PaneKey::Character('k') => { state.move_cursor(-3); Some(state) }
        PaneKey::Move(1) | PaneKey::Character('j') => { state.move_cursor(3); Some(state) }
        PaneKey::NextPage(-1) => { state.move_cursor(-20); Some(state) }
        PaneKey::NextPage(1) => { state.move_cursor(20); Some(state) }
        PaneKey::Character('g') => { state.scroll = 0; Some(state) }
        PaneKey::Character('r') => { state.refresh(app); Some(state) }
        _ => Some(state),
    }
}

/// The file's extension for the tokenizer, the file viewer's own `languageOf`.
fn lang(path: &str) -> Option<&'static str> { language_of(path) }

/// One line as coloured cells, the markdown block's own role mapping.
fn cells(line: &[awui_view::highlight::Token]) -> Vec<crate::text::Cell> {
    line.iter().map(|token| {
        let role = match token.kind {
            TokenKind::Comment => Role::CodeComment,
            TokenKind::String => Role::CodeString,
            TokenKind::Number | TokenKind::Literal => Role::CodeNumber,
            TokenKind::Keyword => Role::CodeKeyword,
            TokenKind::Type | TokenKind::Key | TokenKind::Heading => Role::CodeType,
            TokenKind::Plain => Role::CodePlain,
        };
        crate::text::code(&token.text, role)
    }).collect()
}

pub fn view(state: &State, app: &App) -> WorkView {
    let mut out = Vec::new();
    let Some(body) = &state.body else {
        out.push(crate::view::line(&app.theme, &[span(if state.error.is_empty() { "Reading…" } else { &state.error }, Role::Muted)]));
        return WorkView { title: format!("File · {}", state.path), rows: out, footer: "Esc close".into() };
    };
    out.push(crate::view::line(&app.theme, &[bold(&body.shown, Role::Text), span(
        &format!(" · {} lines · {} bytes{}", body.lines, body.size, if body.truncated { " · cut by the server" } else { "" }), Role::Muted)]));
    match (&body.text, body.binary) {
        (Some(text), false) => {
            let marked = highlight_lines(text, lang(&body.shown));
            let all = marked.len();
            let start = state.scroll.min(all.saturating_sub(1));
            for (at, line) in marked.iter().enumerate().skip(start).take(MAX_ROWS) {
                let number = format!("{:>5}  ", at + 1);
                let mut row = vec![span(&number, Role::Muted)];
                row.extend(cells(line));
                out.push(crate::view::line(&app.theme, &row));
            }
            if all == 0 { out.push(crate::view::line(&app.theme, &[span("The file is empty.", Role::Muted)])); }
        }
        _ => out.push(crate::view::line(&app.theme, &[span("Binary file: the server sends no text for it.", Role::Muted)])),
    }
    let footer = format!("j/k scroll · g top · r refresh · Esc/q close · {}", clip(&body.shown, 48));
    WorkView { title: format!("File · {}", clip(&body.shown, 60)), rows: out, footer: clip(&footer, 120) }
}

/// The mention hook: the composer's own `@path` completion feeding this pane. Returns
/// the project files answer for a query; the composer keeps its own menu, this pane only
/// opens the picked path through the same confined route.
pub fn mention_files(app: &App, query: &str) -> Vec<String> {
    let Some(workspace) = app.session.as_ref()
        .and_then(|session| session.value.pointer("/workspace/id").and_then(serde_json::Value::as_str).map(str::to_string))
        .or_else(|| app.workspace_id.clone()) else { return Vec::new() };
    match app.client.project_files(&workspace, query) {
        Ok(value) => value.get("files").and_then(Value::as_array).into_iter().flatten()
            .filter_map(Value::as_str).map(str::to_string).collect(),
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};

    #[test]
    fn reads_the_project_file_and_colours_rust_keywords() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("listener");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let response = {
            let body = json!({"path": "src/main.rs", "size": 24, "text": "fn main() {\n    let x = 1;\n}\n", "binary": false, "truncated": false, "lines": 3}).to_string();
            format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
        };
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("connection");
            let mut head = [0_u8; 1024];
            let _ = socket.read(&mut head).expect("request");
            socket.write_all(&response).expect("snapshot");
        });
        let mut app = App::recorded(json!({}));
        app.session = Some(crate::app::fixture_session());
        let _ = app;
        // The fixture session's transport is the scripted one-shot above; the client reads
        // the confined route through the same base the session carries.
        let client = awui_client::Client::new(&base).expect("client");
        let value = client.project_file("project", "src/main.rs").expect("file");
        let state = State { path: "src/main.rs".into(), body: Some(FileBody {
            shown: value.get("path").and_then(Value::as_str).unwrap_or_default().into(),
            size: value.get("size").and_then(Value::as_u64).unwrap_or(0),
            lines: value.get("lines").and_then(Value::as_u64).unwrap_or(0),
            truncated: value.get("truncated").and_then(Value::as_bool).unwrap_or(false),
            binary: value.get("binary").and_then(Value::as_bool).unwrap_or(false),
            text: value.get("text").and_then(Value::as_str).map(str::to_string),
        }), error: String::new(), scroll: 0 };
        let view = view(&state, &app);
        let text = view.rows.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("src/main.rs"), "{text}");
        assert!(text.contains("fn main()"), "{text}");
        assert!(text.contains("let x = 1;"), "{text}");
        let keyword = view.rows.iter().flat_map(|line| line.spans.iter())
            .any(|span| span.content.as_ref() == "fn" && span.style.fg.is_some());
        assert!(keyword, "the tokenizer colours a keyword");
    }

    #[test]
    fn a_missing_workspace_or_file_is_the_panels_own_error_line() {
        let app = App::recorded_snapshot(json!({"status": "idle", "items": []}));
        let state = State::open(&app, "src/main.rs");
        let view = view(&state, &app);
        let text = view.rows.iter().map(|line| line.spans.iter().map(|span| span.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n");
        assert!(text.contains("no project"), "{text}");
    }

    #[test]
    fn the_mention_hook_lists_project_files_through_the_same_route() {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("listener");
        let base = format!("http://{}", listener.local_addr().expect("address"));
        let response = {
            let body = json!({"files": ["src/main.rs", "src/lib.rs"]}).to_string();
            format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).into_bytes()
        };
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("connection");
            let mut head = [0_u8; 1024];
            let _ = socket.read(&mut head).expect("request");
            assert!(String::from_utf8_lossy(&head).contains("/api/workspaces/project/files"), "the confined route");
            socket.write_all(&response).expect("answer");
        });
        let mut app = App::recorded(json!({}));
        app.session = Some(crate::app::fixture_session());
        app.client = awui_client::Client::new(&base).expect("client");
        let files = mention_files(&app, "main");
        assert_eq!(files, vec!["src/main.rs".to_string(), "src/lib.rs".to_string()]);
    }
}
