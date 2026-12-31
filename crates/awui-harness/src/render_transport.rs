//! The render MCP server (stdio JSON-RPC): the tool pair the Node extension
//! (`extensions/render-html-mcp.mjs`) served, spoken by this executable itself, so a
//! chat's `session/new` mounts a non-Node stdio server and no bridge process runs the
//! page tools. The wire answers match the extension's: `initialize`/`ping`/`tools/list`,
//! and `tools/call` for `render_html` (a bounded document to `POST /api/render`, the
//! page reference on the reply's last line) and `browser_action` (a bounded page action
//! to `POST /api/render/action`). The chat's render endpoint and token arrive in the
//! environment; the token travels in a header and is never logged or echoed.
//!
//! HTTP lives in `http.rs` — one blocking client, a bounded response — so this file is
//! only the protocol: one JSON object per line on stdin, one answer per line on stdout,
//! a notification (no id) answered by nothing.

use std::io::{BufRead, Write};

use serde_json::{json, Value};

use crate::http::{self, Base};

/// A document past this is refused before the request, as the extension did.
const MAX_HTML_BYTES: usize = 512 * 1024;
const MIN_HEIGHT: f64 = 80.0;
const MAX_HEIGHT: f64 = 2000.0;
const DEFAULT_HEIGHT: f64 = 320.0;
/// The render marker the adapters move into the tool's details (render-token.rs).
const MARKER: &str = "awui-html-render:";

/// The theme variables the tool description names; the reader's own palette.
const THEME_VARS: &str = "--bg --surface --surface-2 --border --text --text-2 --muted --accent --accent-hover --link --ok --danger --warn --info --orange --thinking --font-sans --font-mono";

/// `render_html`'s schema and description, as the extension's product contract states them.
fn render_tool() -> Value {
    let description = format!(
        "awui: show a finished HTML page (chart, table, diagram, mockup) inline in this chat, above your final text reply; call it before writing that reply. \
         Write one complete, self-contained document with inline <style> and <script> and no external <script src> for its logic (remote data urls over https are fine). \
         Style it from the reader's theme variables, already set on :root and matching the light or dark page around the frame: \
         {THEME_VARS}. The body starts with var(--bg) and var(--text); set only the rest. Keep the page short enough to read at a glance; a height below the content height makes the rest scroll inside the frame. \
         The reader already sees the page, so the reply should not announce it or say where it is: add only what the page doesn't say."
    );
    json!({
        "name": "render_html",
        "description": description,
        "inputSchema": {
            "type": "object",
            "required": ["html", "title", "height"],
            "properties": {
                "html": {"type": "string", "description": "The complete HTML document."},
                "title": {"type": "string", "description": "Short name for the page."},
                "height": {"type": "number", "description": "Frame height in CSS pixels, 80-2000; 320 is a good default. Shorter than the content and the rest scrolls."},
            },
        },
    })
}

/// `browser_action`'s schema, as the extension states it.
fn browser_tool() -> Value {
    json!({
        "name": "browser_action",
        "description":
            "awui: take a small bounded action on a previously agent-rendered page in this chat. Allowed actions: snapshot (enumerate controls), click (non-link button only), fill (text input textarea or select), scroll (bounded distance), screenshot (returns an image resource), close (tear down in-memory tab). \
             Pass the page's renderId (the id from the render_html result) and a bounded CSS selector. No URL, remote navigation, arbitrary JavaScript, cookies, storage profiles, new windows, or data exfiltration is supported: only stored HTML on a fixed render-origin is controllable. Use snapshot to learn controls before filling/clicking. Close inactive in-memory pages when done.",
        "inputSchema": {
            "type": "object",
            "required": ["renderId", "action"],
            "properties": {
                "renderId": {"type": "string", "description": "The 32-hex page id returned by render_html (not a URL)."},
                "action": {"type": "string", "enum": ["snapshot", "click", "fill", "scroll", "screenshot", "close"], "description": "The one bounded per-page action or lifecycle command"},
                "selector": {"type": "string", "description": "Bounded CSS selector (max 512 bytes) required for click/fill. Optional on snapshot to restrict listing."},
                "value": {"type": "string", "description": "For fill: text (up to 4096 chars) to assign to a text input or editable control."},
                "amount": {"type": "number", "description": "For scroll: signed integer CSS pixels within ±10000."},
            },
        },
    })
}

fn text_content(text: String) -> Value {
    json!({"content": [{"type": "text", "text": text}]})
}

fn failure(message: impl AsRef<str>) -> Value {
    let mut result = text_content(message.as_ref().to_string());
    result["isError"] = json!(true);
    result
}

/// The one-line trimmed text of an HTTP failure body, bounded like the extension's.
fn detail_of(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let trimmed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    trimmed.chars().take(200).collect()
}

/// The chat's render endpoint pair, read once from the environment.
#[derive(Debug, Clone)]
pub struct Endpoint {
    /// The render route itself, `http://127.0.0.1:<port>/api/render`: a call adds only what follows it.
    pub url: String,
    pub token: String,
}

impl Endpoint {
    pub fn from_env() -> Option<Self> {
        let url = std::env::var("AWUI_RENDER_URL").ok().filter(|url| !url.is_empty())?;
        let token = std::env::var("AWUI_RENDER_TOKEN").ok().filter(|token| !token.is_empty())?;
        Some(Self { url, token })
    }

    fn base(&self) -> Result<Base, String> {
        http::parse_base(&self.url)
    }

    /// One POST with the chat's token header. `http.rs::call` sends a fixed header set,
    /// so the token is carried by pre-authorizing here: the route accepts the header
    /// `X-Awui-Render-Token`, which `call` cannot name — this wraps the socket path with
    /// the one extra header, bounded exactly as `call` bounds its response.
    fn signed_call(&self, path: &str, body: Value) -> Result<Value, String> {
        let base = self.base()?;
        let payload = serde_json::to_vec(&body).map_err(|error| error.to_string())?;
        let answer = post_json(&base, path, &payload, &self.token)?;
        serde_json::from_slice(&answer).map_err(|_| format!("the chat's render endpoint answered nothing readable: {}", detail_of(&answer)))
    }
}

/// One HTTP POST with the render token header, through `http.rs`'s socket rules
/// (bounded body, close after one response). Kept here rather than widening
/// `http.rs::call`, whose fixed header set the OpenCode adapter relies on.
fn post_json(base: &Base, path: &str, payload: &[u8], token: &str) -> Result<Vec<u8>, String> {
    let mut stream = connect(base)?;
    let head = format!(
        "POST {}{} HTTP/1.1\r\nHost: {}:{}\r\nAccept: application/json\r\nContent-Type: application/json\r\nX-Awui-Render-Token: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        base.prefix, path, base.host, base.port, token, payload.len()
    );
    use std::io::Read as _;
    stream.write_all(head.as_bytes()).map_err(|error| error.to_string())?;
    stream.write_all(payload).map_err(|error| error.to_string())?;
    stream.flush().map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    stream.take(http::MAX_BODY as u64).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    http::read_response(&bytes)
}

fn connect(base: &Base) -> Result<std::net::TcpStream, String> {
    use std::net::TcpStream;
    let address = (base.host.as_str(), base.port);
    TcpStream::connect(address).map_err(|error| error.to_string())
}

/// The render bridge: the endpoint pair plus the two tool answers.
pub struct Bridge {
    endpoint: Option<Endpoint>,
}

impl Bridge {
    pub fn new(endpoint: Option<Endpoint>) -> Self {
        Self { endpoint }
    }

    /// One JSON-RPC frame's answer, or none for a notification.
    pub fn respond(&mut self, message: &Value) -> Option<Value> {
        let id = message.get("id").filter(|id| id.is_string() || id.is_number()).cloned()?;
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let params = message.get("params").cloned().unwrap_or(json!({}));
        let answer = |result: Value| json!({"jsonrpc": "2.0", "id": id.clone(), "result": result});
        let error = |code: i64, text: String| json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}});
        match method {
            "initialize" => {
                let mut result = json!({
                    "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18"),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "awui", "title": "awui", "version": "1"},
                });
                if self.endpoint.is_some() {
                    result["instructions"] = json!("awui is the web UI running this chat. render_html shows a finished HTML page inline in the chat; browser_action drives a page you rendered. Both are awui's own tools, not a third-party server.");
                }
                Some(answer(result))
            }
            "ping" => Some(answer(json!({}))),
            "tools/list" => {
                let tools = if self.endpoint.is_some() { vec![render_tool(), browser_tool()] } else { Vec::new() };
                Some(answer(json!({"tools": tools})))
            }
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let known = matches!(name, "render_html" | "browser_action");
                if !known || self.endpoint.is_none() {
                    return Some(error(-32602, format!("Unknown tool: {name}")));
                }
                let endpoint = self.endpoint.as_ref().expect("checked above");
                let result = if name == "render_html" { Self::render(endpoint, params.get("arguments").unwrap_or(&json!({}))) } else { Self::page_action(endpoint, params.get("arguments").unwrap_or(&json!({}))) };
                Some(answer(result))
            }
            other => Some(error(-32601, format!("Method not found: {other}"))),
        }
    }

    /// `render_html`: the bounded document to `POST /api/render`; the page reference
    /// rides on the reply's last line, where every adapter looks for it.
    fn render(endpoint: &Endpoint, args: &Value) -> Value {
        let html = args.get("html").and_then(Value::as_str).unwrap_or("");
        if html.trim().is_empty() {
            return failure("html is empty: pass a complete HTML document");
        }
        let bytes = html.len();
        if bytes > MAX_HTML_BYTES {
            return failure(format!("html is {} KB; the limit is {} KB", bytes / 1024, MAX_HTML_BYTES / 1024));
        }
        let title = args.get("title").and_then(Value::as_str).map(str::trim).filter(|title| !title.is_empty()).unwrap_or("HTML").to_string();
        let height = args.get("height").and_then(Value::as_f64).filter(|height| height.is_finite()).map(|height| height.round().clamp(MIN_HEIGHT, MAX_HEIGHT)).unwrap_or(DEFAULT_HEIGHT);
        let body = json!({"html": html, "title": title, "height": height});
        match endpoint.signed_call("", body) {
            Ok(page) => {
                let id = page.get("id").and_then(Value::as_str).unwrap_or("");
                let reference = json!({"id": id, "title": title, "height": height as i64});
                text_content(format!("Rendered \"{title}\" into the chat. The page is above; do not describe or restate it in your reply.\n{MARKER} {reference}"))
            }
            Err(reason) => failure(format!("the chat's render endpoint refused the page: {}", one_line(&reason, 200))),
        }
    }

    /// `browser_action`: the bounded page action to `POST /api/render/action`; only the
    /// fields the action itself takes travel — the route refuses anything from another
    /// action — and a refusal is a typed failure result, never a hang.
    fn page_action(endpoint: &Endpoint, args: &Value) -> Value {
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        let mut body = json!({
            "renderId": args.get("renderId").and_then(Value::as_str).unwrap_or(""),
            "action": action,
        });
        if matches!(action, "click" | "fill") {
            if let Some(value) = args.get("selector").and_then(Value::as_str) { body["selector"] = json!(value); }
        }
        if action == "snapshot" {
            if let Some(value) = args.get("selector").and_then(Value::as_str) { body["selector"] = json!(value); }
        }
        if action == "fill" {
            if let Some(value) = args.get("value").and_then(Value::as_str) { body["value"] = json!(value); }
        }
        if action == "scroll" {
            if let Some(amount) = args.get("amount").and_then(Value::as_f64) { body["amount"] = json!(amount); }
        }
        if matches!(action, "snapshot" | "screenshot") {
            if let Some(theme) = args.get("theme") { body["theme"] = theme.clone(); }
        }
        match endpoint.signed_call("/action", body) {
            Ok(answer) => text_content(answer.to_string()),
            Err(reason) => failure(format!("page action unavailable: {}", one_line(&reason, 300))),
        }
    }
}

fn one_line(text: &str, max: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

/// The actual stdio endpoint. It does no scheduling, polling, or server startup.
pub fn run_stdio() -> u8 {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut bridge = Bridge::new(Endpoint::from_env());
    for line in std::io::BufReader::new(stdin.lock()).lines() {
        let Ok(line) = line else { return 1 };
        if line.trim().is_empty() { continue }
        let message = match serde_json::from_str::<Value>(&line) {
            Ok(message) => message,
            Err(_) => {
                let _ = writeln!(out, "{}", json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "Parse error"}}));
                continue;
            }
        };
        if let Some(answer) = bridge.respond(&message) {
            let _ = writeln!(out, "{answer}");
            let _ = out.flush();
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    /// One local render endpoint: `/api/render` answers a page reference, `/api/render/action`
    /// echoes the fields it was given, so the bridge's two calls are proven against a
    /// real socket without a server or harness.
    fn endpoint_of(listener: &std::net::TcpListener) -> Endpoint {
        let port = listener.local_addr().unwrap().port();
        Endpoint { url: format!("http://127.0.0.1:{port}/api/render"), token: "r0ken".into() }
    }

    /// Read one request to its end (the client always sends `Connection: close`, so the
    /// stream ends with the body) and assert what it carried, before answering.
    fn serve_once(listener: &std::net::TcpListener, answer: &str, want: impl Fn(&str)) {
        listener.set_nonblocking(false).ok();
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let taken = stream.read(&mut chunk).unwrap_or(0);
            if taken == 0 { break }
            buffer.extend_from_slice(&chunk[..taken]);
            let text = String::from_utf8_lossy(&buffer).to_string();
            if let Some(at) = text.find("\r\n\r\n") {
                let length: usize = text[..at].split("Content-Length: ").nth(1).and_then(|rest| rest.split("\r\n").next()).and_then(|number| number.parse().ok()).unwrap_or(0);
                if buffer.len() >= at + 4 + length { break }
            }
        }
        let request = String::from_utf8_lossy(&buffer).to_string();
        want(&request);
        let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
        stream.write_all(response.as_bytes()).unwrap();
        stream.flush().unwrap();
        // The client reads to close, so the socket goes now, not after the answer arrives late.
        drop(stream);
    }

    fn serve(listener: &std::net::TcpListener, answer: String, want: impl Fn(&str) + Send + 'static) -> std::thread::JoinHandle<()> {
        let listener_owned = listener.try_clone().unwrap();
        std::thread::spawn(move || serve_once(&listener_owned, &answer, want))
    }

    /// One request answered with an explicit status: the route's refusal statuses
    /// (422 and friends) are what `read_response` turns into the bridge's Err.
    fn serve_status(listener: &std::net::TcpListener, status: u16, phrase: &str, answer: &str) -> std::thread::JoinHandle<()> {
        let listener_owned = listener.try_clone().unwrap();
        let answer = answer.to_string();
        let phrase = phrase.to_string();
        std::thread::spawn(move || {
            listener_owned.set_nonblocking(false).ok();
            let (mut stream, _) = listener_owned.accept().unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let taken = stream.read(&mut chunk).unwrap_or(0);
                if taken == 0 { break }
                buffer.extend_from_slice(&chunk[..taken]);
                let text = String::from_utf8_lossy(&buffer).to_string();
                if let Some(at) = text.find("\r\n\r\n") {
                    let length: usize = text[..at].split("Content-Length: ").nth(1).and_then(|rest| rest.split("\r\n").next()).and_then(|number| number.parse().ok()).unwrap_or(0);
                    if buffer.len() >= at + 4 + length { break }
                }
            }
            let response = format!("HTTP/1.1 {status} {phrase}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
            use std::io::Write as _;
            stream.write_all(response.as_bytes()).unwrap();
            drop(stream);
        })
    }

    #[test]
    fn initialize_lists_tools_and_refuses_unknown_without_an_endpoint() {
        let mut bare = Bridge::new(None);
        let init = bare.respond(&json!({"id": 1, "method": "initialize", "params": {}})).unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "awui");
        assert!(init["result"]["instructions"].is_null());
        let tools = bare.respond(&json!({"id": 2, "method": "tools/list"})).unwrap();
        assert_eq!(tools["result"]["tools"], json!([]));
        assert_eq!(bare.respond(&json!({"id": 3, "method": "tools/call", "params": {"name": "render_html"}})).unwrap()["error"]["code"], -32602);
        assert_eq!(bare.respond(&json!({"id": 4, "method": "bogus"})).unwrap()["error"]["code"], -32601);
        // A notification (no id) is answered by nothing.
        assert!(bare.respond(&json!({"method": "tools/list"})).is_none());
    }

    #[test]
    fn an_endpoint_lists_both_tools_with_their_schemas() {
        let mut bridge = Bridge::new(Some(Endpoint { url: "http://127.0.0.1:4783".into(), token: "t".into() }));
        let tools = bridge.respond(&json!({"id": 1, "method": "tools/list"})).unwrap()["result"]["tools"].as_array().unwrap().clone();
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0]["name"], "render_html");
        assert_eq!(tools[0]["inputSchema"]["required"], json!(["html", "title", "height"]));
        assert_eq!(tools[1]["name"], "browser_action");
        assert_eq!(tools[1]["inputSchema"]["properties"]["action"]["enum"].as_array().unwrap().len(), 6);
    }

    #[test]
    fn render_html_posts_the_token_and_carries_the_marker() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let served = serve(&listener, json!({"id": "0123456789abcdef0123456789abcdef", "url": "/x"}).to_string(), |request| {
            assert!(request.contains("X-Awui-Render-Token: r0ken"), "{request}");
            assert!(request.contains("POST /api/render HTTP/1.1"));
            let body = request.split("\r\n\r\n").nth(1).unwrap_or("");
            let parsed: Value = serde_json::from_str(body).unwrap();
            assert_eq!(parsed["title"], "Chart");
            assert_eq!(parsed["height"], 2000.0, "the tool clamps the height it forwards");
        });
        let mut bridge = Bridge::new(Some(Endpoint { url: format!("http://127.0.0.1:{port}/api/render"), token: "r0ken".into() }));
        let answer = bridge.respond(&json!({"id": 1, "method": "tools/call", "params": {"name": "render_html", "arguments": {"html": "<html>a</html>", "title": "Chart", "height": 9000}}})).unwrap();
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("awui-html-render:"), "{text}");
        let marker = text.split("awui-html-render:").nth(1).unwrap().trim();
        let reference: Value = serde_json::from_str(marker).unwrap();
        assert_eq!(reference["height"], 2000.0, "the height is clamped to the tool's own bound");
        assert_eq!(reference["title"], "Chart");
        served.join().unwrap();
    }

    #[test]
    fn an_empty_or_oversized_document_is_refused_before_the_request() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = endpoint_of(&listener);
        let mut bridge = Bridge::new(Some(endpoint));
        let empty = bridge.respond(&json!({"id": 1, "method": "tools/call", "params": {"name": "render_html", "arguments": {"html": "  ", "title": "x", "height": 100}}})).unwrap();
        assert_eq!(empty["result"]["isError"], true);
        assert!(empty["result"]["content"][0]["text"].as_str().unwrap().contains("html is empty"));
        let huge = "x".repeat(600 * 1024);
        let oversized = bridge.respond(&json!({"id": 2, "method": "tools/call", "params": {"name": "render_html", "arguments": {"html": huge, "title": "x", "height": 100}}})).unwrap();
        assert!(oversized["result"]["content"][0]["text"].as_str().unwrap().contains("the limit is 512 KB"));
        // No request was served: the refusals happened in-process.
        assert!(listener.set_nonblocking(true).is_ok());
        assert!(listener.accept().is_err(), "no connection should have been made");
    }

    #[test]
    fn browser_action_forwards_only_the_known_fields() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let answer_body = json!({"renderId": "a".repeat(32), "action": "snapshot", "elements": [], "console": []});
        let served = serve(&listener, answer_body.to_string(), |request| {
            assert!(request.contains("POST /api/render/action HTTP/1.1"));
            let body: Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap_or("{}")).unwrap();
            assert_eq!(body["renderId"], "a".repeat(32));
            assert_eq!(body["action"], "snapshot");
            assert!(body.get("amount").is_none(), "a snapshot carries no scroll amount");
            assert!(body.get("value").is_none());
        });
        let mut bridge = Bridge::new(Some(Endpoint { url: format!("http://127.0.0.1:{port}/api/render"), token: "r0ken".into() }));
        let answer = bridge.respond(&json!({"id": 1, "method": "tools/call", "params": {"name": "browser_action", "arguments": {"renderId": "a".repeat(32), "action": "snapshot", "amount": 5}}})).unwrap();
        assert!(answer["result"]["content"][0]["text"].is_string());
        assert!(answer["result"]["isError"].is_null());
        served.join().unwrap();
    }

    #[test]
    fn a_refused_action_is_a_typed_failure_result() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = r#"{"code":"selector_ambiguous","message":"That selector must match exactly one editable input"}"#;
        // The refusal answers with the route's own status, not 200: `read_response` makes
        // it an Err, and the bridge types it as a failure result.
        let served = serve_status(&listener, 422, "Unprocessable Entity", body);
        let mut bridge = Bridge::new(Some(Endpoint { url: format!("http://127.0.0.1:{port}/api/render"), token: "r0ken".into() }));
        let answer = bridge.respond(&json!({"id": 1, "method": "tools/call", "params": {"name": "browser_action", "arguments": {"renderId": "a".repeat(32), "action": "fill", "selector": "#x", "value": "y"}}})).unwrap();
        assert_eq!(answer["result"]["isError"], true, "{answer}");
        assert!(answer["result"]["content"][0]["text"].as_str().unwrap().contains("selector_ambiguous"));
        served.join().unwrap();
    }

    #[test]
    fn an_endpoint_down_is_a_failure_not_a_hang() {
        // Port 1 on loopback is closed in every sane environment; the connect fails fast.
        let mut bridge = Bridge::new(Some(Endpoint { url: "http://127.0.0.1:1".into(), token: "r0ken".into() }));
        let answer = bridge.respond(&json!({"id": 1, "method": "tools/call", "params": {"name": "render_html", "arguments": {"html": "<p>x</p>", "title": "x", "height": 100}}})).unwrap();
        assert_eq!(answer["result"]["isError"], true);
        assert!(answer["result"]["content"][0]["text"].as_str().unwrap().contains("render endpoint"));
    }
}
