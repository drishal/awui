//! Blocking JSON calls, with bounded bodies, explicit timeouts, and redacted credentials.
//! Sends return accepted rather than settled: run output belongs to the SSE stream.
//! The optional header is shared with streaming but never printed or returned to callers.
use crate::types::{Bootstrap, ChatConfig, ChatSnapshot, Health, InteractionAnswer, ResumeOptions, ServerTheme, SessionsOverview, Workspace};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;
use std::time::Duration;
use thiserror::Error;
/// Largest JSON response this client retains before decoding it (16 MiB).
pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const IDEMPOTENCY_HEADER: &str = "Idempotency-Key";

/// A transport failure, a structured server refusal, or an invalid response.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ClientError {
    #[error("HTTP {status}: {code}: {message}")]
    Http {
        status: u16,
        code: String,
        message: String,
    },
    #[error("cannot reach the awui server: {0}")]
    Transport(String),
    #[error("response could not be decoded: {0}")]
    Decode(String),
}

#[derive(Clone)]
pub(crate) struct ExtraHeader {
    pub name: String,
    pub value: String,
}

#[derive(Clone)]
pub(crate) struct StreamConfig {
    pub base: String,
    pub header: Option<ExtraHeader>,
    pub agent: ureq::Agent,
}

/// Construction options. Debug names the header but never prints its value.
#[derive(Clone)]
pub struct ClientBuilder {
    base: String,
    header: Option<ExtraHeader>,
    timeout: Duration,
}

impl fmt::Debug for ClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientBuilder")
            .field("base", &self.base)
            .field(
                "extra_header",
                &self.header.as_ref().map(|header| &header.name),
            )
            .field("timeout", &self.timeout)
            .finish()
    }
}

impl ClientBuilder {
    /// Add one caller-supplied header, such as `Cookie`, to every request including SSE.
    /// No cookie store exists: credentials are not persisted or replayed to another origin.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.header = Some(ExtraHeader {
            name: name.into(),
            value: value.into(),
        });
        self
    }

    /// Set the whole-call budget for non-stream requests, including body reads.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Validate the base URL and credential syntax before spawning any request.
    pub fn build(self) -> Result<Client, ClientError> {
        let base = valid_base(&self.base)?;
        if let Some(header) = &self.header {
            validate_header(&header.name, &header.value)?;
        }
        let config = ureq::Agent::config_builder()
            .user_agent("awui-client")
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(self.timeout))
            .timeout_connect(Some(self.timeout.min(Duration::from_secs(10))))
            .timeout_recv_response(Some(self.timeout))
            .timeout_per_read(Some(self.timeout))
            .http_status_as_error(false)
            .build();
        Ok(Client {
            inner: std::sync::Arc::new(ClientInner {
                base,
                header: self.header,
                agent: config.into(),
                // One mutating call keeps one key across a lost-answer retry; another body gets another.
                keys: Mutex::<HashMap<String, String>>::new(HashMap::new()),
            }),
        })
    }
}

struct ClientInner {
    base: String,
    header: Option<ExtraHeader>,
    agent: ureq::Agent,
    keys: Mutex<HashMap<String, String>>,
}

/// A cheap-to-clone connection-pool handle. It retains configured headers only for requests.
#[derive(Clone)]
pub struct Client {
    inner: std::sync::Arc<ClientInner>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.inner.base)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Create a blocking client with a 30-second whole-call timeout.
    pub fn new(base: impl Into<String>) -> Result<Self, ClientError> {
        Self::builder(base).build()
    }

    /// Configure one extra header or the request timeout.
    pub fn builder(base: impl Into<String>) -> ClientBuilder {
        let base = base.into();
        ClientBuilder {
            base: base.trim_end_matches('/').to_string(),
            header: None,
            timeout: DEFAULT_TIMEOUT,
        }
    }
    /// Project-relative source paths for a file picker, bounded by the server's own file query.
    pub fn project_files(&self, workspace_id: &str, query: &str) -> Result<Value, ClientError> {
        self.get_json(&format!("/api/workspaces/{}/files?q={}", path_segment(workspace_id), query_value(query)))
    }
    /// A project-relative source file. The server resolves and confines the path inside its workspace.
    pub fn project_file(&self, workspace_id: &str, path: &str) -> Result<Value, ClientError> {
        self.get_json(&format!("/api/workspaces/{}/file?path={}", path_segment(workspace_id), query_value(path)))
    }

    /// List projects and sessions, including live status and an approval's `asking` mark.
    /// Confirm this is awui, not an unrelated program on the recorded port.
    pub fn health(&self) -> Result<Health, ClientError> {
        self.get_json("/api/health")
    }

    pub fn sessions(&self) -> Result<SessionsOverview, ClientError> {
        self.get_json("/api/sessions")
    }

    /// Alias for callers that use `list_*` for all resource reads.
    pub fn list_sessions(&self) -> Result<SessionsOverview, ClientError> {
        self.sessions()
    }

    /// Read harness capabilities and the server's initial UI data.
    pub fn bootstrap(&self) -> Result<Bootstrap, ClientError> {
        self.get_json("/api/bootstrap")
    }

    /// The server's active colour scheme as the web UI's custom properties, for a client that draws its own pixels.
    /// `source` is `"default"` (no scheme: draw the built-in light or dark) or a scheme's origin; `vars` is empty then.
    pub fn theme(&self) -> Result<ServerTheme, ClientError> {
        self.get_json("/api/theme")
    }
    /// A plain open carried no idempotency key; existing interactive callers keep that behavior.
    /// Open a project under the server's own roots and return its identity. This starts no harness.
    pub fn open_workspace(&self, path: &str) -> Result<Workspace, ClientError> {
        self.post_json("/api/workspaces/open", &json!({ "path": path }))
    }

    /// Every change from a headless invocation carries a receipt, not only prompts.
    pub fn open_workspace_with_key(&self, path: &str, idempotency_key: Option<&str>) -> Result<Workspace, ClientError> {
        self.post_json_with_key("/api/workspaces/open", &json!({ "path": path }), idempotency_key)
    }

    /// The request identity includes its origin, matching a full-URL HTTP request.
    pub fn open_workspace_with_key_at(&self, base: &str, path: &str, idempotency_key: Option<&str>) -> Result<Workspace, ClientError> {
        let key = self.request(self.inner.agent.post(format!("{base}/api/workspaces/open")), idempotency_key)?;
        let (status, bytes) = read_response(
            key.header("Content-Type", "application/json").send(json_body(&json!({ "path": path }))?)
        )?;
        if !(200..300).contains(&status) {
            return Err(server_error(status, &bytes));
        }
        serde_json::from_slice(&bytes).map_err(|error| ClientError::Decode(error.to_string()))
    }

    /// Open a fake or real harness chat. Its model config can be patched afterwards.
    pub fn create_chat(&self, harness_id: &str, workspace_id: &str) -> Result<ChatSnapshot, ClientError> {
        self.create_chat_with(harness_id, workspace_id, None)
    }

    /// Supply a model at creation so the server's first harness start already uses it.
    pub fn create_chat_with(
        &self,
        harness_id: &str,
        workspace_id: &str,
        model: Option<&str>,
    ) -> Result<ChatSnapshot, ClientError> {
        let mut body = json!({ "harnessId": harness_id, "workspaceId": workspace_id });
        if let Some(model) = model {
            body["model"] = json!(model);
        }
        self.create_chat_with_key(&body, None)
    }

    /// The same creation request with the CLI's idempotency receipt.
    pub fn create_chat_with_key(&self, body: &Value, key: Option<&str>) -> Result<ChatSnapshot, ClientError> {
        self.post_json_with_key("/api/chats", body, key)
    }

    /// Resume without optional lease flags, as the terminal clients do.
    pub fn resume_chat(
        &self,
        harness_id: &str,
        workspace_id: &str,
        session_id: &str,
    ) -> Result<ChatSnapshot, ClientError> {
        self.resume_chat_with(harness_id, workspace_id, session_id, &ResumeOptions::default(), None)
    }

    /// Reclaim a native lease or ignore herdr only when the command explicitly asks.
    pub fn resume_chat_with(
        &self,
        harness_id: &str,
        workspace_id: &str,
        session_id: &str,
        options: &ResumeOptions,
        idempotency_key: Option<&str>,
    ) -> Result<ChatSnapshot, ClientError> {
        let mut body = json!({ "harnessId": harness_id, "workspaceId": workspace_id, "sessionId": session_id });
        if options.reclaim {
            body["reclaim"] = json!(true);
        }
        if options.ignore_herdr {
            body["ignoreHerdr"] = json!(true);
        }
        self.post_json_with_key("/api/chats/resume", &body, idempotency_key)
    }

    /// Accept a normal prompt. Any 2xx answers success; the run settles only through a status event.
    /// Read a complete chat, including its items and the stream cursor to subscribe after.
    pub fn get_chat(&self, chat_id: &str) -> Result<ChatSnapshot, ClientError> {
        self.get_json(&format!("/api/chats/{}", path_segment(chat_id)))
    }

    /// Accept a normal prompt. Any 2xx answers success; the run settles only through a status event.
    pub fn send_message(&self, chat_id: &str, text: &str) -> Result<(), ClientError> {
        self.send_message_with_key(chat_id, text, None)
    }

    /// Accept a prompt and optionally attach `Idempotency-Key` for an uncertain retry.
    pub fn send_message_with_key(
        &self,
        chat_id: &str,
        text: &str,
        idempotency_key: Option<&str>,
    ) -> Result<(), ClientError> {
        self.post_unit(
            &format!("/api/chats/{}/messages", path_segment(chat_id)),
            &json!({ "text": text }),
            idempotency_key,
        )
    }

    /// Ask the harness to stop. This acknowledgement is not a settled status.
    pub fn stop(&self, chat_id: &str) -> Result<(), ClientError> {
        self.post_unit(
            &format!("/api/chats/{}/abort", path_segment(chat_id)),
            &json!({}),
            None,
        )
    }

    /// Answer an approval, question, form, or editor using its protocol answer object.
    pub fn answer_request(
        &self,
        chat_id: &str,
        request_id: &str,
        answer: &InteractionAnswer,
    ) -> Result<(), ClientError> {
        self.post_unit(
            &format!(
                "/api/chats/{}/requests/{}",
                path_segment(chat_id),
                path_segment(request_id)
            ),
            &json!({ "answer": answer }),
            None,
        )
    }

    /// Change model and optional thinking level, returning the server's complete config.
    pub fn set_model(
        &self,
        chat_id: &str,
        model: &str,
        thinking_level: Option<&str>,
    ) -> Result<ChatConfig, ClientError> {
        let patch = match thinking_level {
            Some(level) => json!({ "model": model, "thinkingLevel": level }),
            None => json!({ "model": model }),
        };
        self.patch_json(
            &format!("/api/chats/{}/config", path_segment(chat_id)),
            &patch,
        )
    }

    /// Change only the thinking level.
    pub fn set_thinking(
        &self,
        chat_id: &str,
        thinking_level: &str,
    ) -> Result<ChatConfig, ClientError> {
        self.set_thinking_level(chat_id, thinking_level)
    }

    /// The longer form of `set_thinking`, for call sites aligned to the JSON field name.
    /// Patch a chat's configuration with a JSON object (`model`, `thinkingLevel`, `permissionMode`, …).
    pub fn patch_config(&self, chat_id: &str, patch: &serde_json::Value) -> Result<ChatConfig, ClientError> {
        self.patch_json(&format!("/api/chats/{}/config", path_segment(chat_id)), patch)
    }

    pub fn set_thinking_level(
        &self,
        chat_id: &str,
        level: &str,
    ) -> Result<ChatConfig, ClientError> {
        self.patch_json(
            &format!("/api/chats/{}/config", path_segment(chat_id)),
            &json!({ "thinkingLevel": level }),
        )
    }

    /// Return the title the server accepted after trimming and validation.
    pub fn rename(&self, chat_id: &str, title: &str) -> Result<String, ClientError> {
        let result: Value = self.post_json(
            &format!("/api/chats/{}/rename", path_segment(chat_id)),
            &json!({ "name": title }),
        )?;
        result
            .get("title")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| ClientError::Decode("rename response has no string title".into()))
    }

    /// Close a live chat without altering its harness session record.
    /// Both servers use `POST /dispose`, not `DELETE /api/chats/:id`.
    pub fn close(&self, chat_id: &str) -> Result<(), ClientError> {
        self.post_unit(
            &format!("/api/chats/{}/dispose", path_segment(chat_id)),
            &json!({}),
            None,
        )
    }

    /// Alias for the session list's Delete action.
    pub fn delete(&self, chat_id: &str) -> Result<(), ClientError> {
        self.close(chat_id)
    }

    pub(crate) fn stream_config(&self) -> StreamConfig {
        // StopHandle calls Agent::shutdown on a clone: its socket handle interrupts a
        // blocked read without borrowing the client's private transport.
        let agent = ureq::Agent::config_builder()
            .user_agent("awui-client")
            .proxy(None)
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(DEFAULT_TIMEOUT))
            .timeout_per_read(None)
            .input_buffer_size(128 * 1024)
            .build()
            .into();
        StreamConfig {
            base: self.inner.base.clone(),
            header: self.inner.header.clone(),
            agent,
        }
    }

    fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        self.decode(
            self.request(self.inner.agent.get(self.url(path)), None)?
                .call(),
        )
    }

    fn post_json_with_key<T: serde::de::DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        key: Option<&str>,
    ) -> Result<T, ClientError> {
        let request = self.request(self.inner.agent.post(self.url(path)), key)?;
        self.decode(
            request
                .header("Content-Type", "application/json")
                .send(json_body(body)?),
        )
    }

    fn post_json<T: serde::de::DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        let request = self.request(self.inner.agent.post(self.url(path)), None)?;
        self.decode(
            request
                .header("Content-Type", "application/json")
                .send(json_body(body)?),
        )
    }

    fn post_unit<B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        key: Option<&str>,
    ) -> Result<(), ClientError> {
        let request = self.request(self.inner.agent.post(self.url(path)), key)?;
        self.discard(
            request
                .header("Content-Type", "application/json")
                .send(json_body(body)?),
        )
    }

    fn patch_json<T: serde::de::DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        let request = self.request(self.inner.agent.patch(self.url(path)), None)?;
        self.decode(
            request
                .header("Content-Type", "application/json")
                .send(json_body(body)?),
        )
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.inner.base, path)
    }

    fn request<B>(
        &self,
        request: ureq::RequestBuilder<B>,
        key: Option<&str>,
    ) -> Result<ureq::RequestBuilder<B>, ClientError> {
        let mut request = request.header("Accept", "application/json");
        if let Some(header) = &self.inner.header {
            request = request.header(&header.name, &header.value);
        }
        if let Some(key) = key {
            validate_header(IDEMPOTENCY_HEADER, key)?;
            request = request.header(IDEMPOTENCY_HEADER, key);
        }
        Ok(request)
    }

    fn decode<T: serde::de::DeserializeOwned>(
        &self,
        result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<T, ClientError> {
        let (status, bytes) = read_response(result)?;
        if !(200..300).contains(&status) {
            return Err(server_error(status, &bytes));
        }
        serde_json::from_slice(&bytes).map_err(|error| ClientError::Decode(error.to_string()))
    }

    fn discard(
        &self,
        result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<(), ClientError> {
        let (status, bytes) = read_response(result)?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(server_error(status, &bytes))
        }
    }
    /// A receipt derives from the complete request, so a retry cannot repeat another body or route.
    pub fn idempotency_key(&self, method: &str, route: &str, body: &Value) -> Result<String, ClientError> {
        let serialized = json_body(body)?;
        let request_id = format!("{method} {route} {serialized}");
        if let Some(key) = self.inner.keys.lock().map_err(|_| ClientError::Transport("idempotency receipt lock failed".into()))?.get(&request_id) {
            return Ok(key.clone());
        }
        let bytes: [u8; 16] = rand::random();
        let mut key = String::with_capacity(36);
        for (index, byte) in bytes.iter().enumerate() {
            // UUID versions and variants keep the receipt familiar without sharing chat ids.
            let value = match index {
                6 => (byte & 0x0f) | 0x40,
                8 => (byte & 0x3f) | 0x80,
                _ => *byte,
            };
            key.push_str(&format!("{value:02x}"));
            if matches!(index, 3 | 5 | 7 | 9) {
                key.push('-');
            }
        }
        self.inner.keys.lock().map_err(|_| ClientError::Transport("idempotency receipt lock failed".into()))?.insert(request_id, key.clone());
        Ok(key)
    }
}

fn json_body(body: &(impl Serialize + ?Sized)) -> Result<String, ClientError> {
    serde_json::to_string(body)
        .map_err(|error| ClientError::Decode(format!("request could not be encoded: {error}")))
}

/// Both the current TypeScript and Rust servers expect http; custom deployments can use https
/// only when their ureq build carries TLS. Non-local IP literals are not silently altered. This build defaults to loopback/Tailscale http.
fn valid_base(base: &str) -> Result<String, ClientError> {
    let url = ureq::http::Uri::try_from(base)
        .map_err(|error| ClientError::Transport(format!("invalid server URL: {error}")))?;
    if !matches!(url.scheme_str(), Some("http" | "https"))
        || url.host().is_none()
        || url.authority().is_none()
    {
        return Err(ClientError::Transport(
            "server URL must have an http(s) scheme and host".into(),
        ));
    }
    if url.query().is_some() || base.contains('#') || (!url.path().is_empty() && url.path() != "/")
    {
        return Err(ClientError::Transport(
            "server URL must be an origin without a path, query, or fragment".into(),
        ));
    }
    Ok(base.trim_end_matches('/').to_string())
}

/// Escape an opaque server id so it cannot add a query, fragment, or another route.
pub(crate) fn path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Escape one query value with the same unreserved set as a route segment.
fn query_value(value: &str) -> String {
    path_segment(value)
}

pub(crate) fn validate_header(name: &str, value: &str) -> Result<(), ClientError> {
    let name_ok = !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte));
    let value_ok = !value.bytes().any(|byte| matches!(byte, b'\r' | b'\n' | 0));
    if name_ok && value_ok {
        Ok(())
    } else {
        Err(ClientError::Transport(
            "invalid authentication or idempotency header".into(),
        ))
    }
}

fn read_response(
    result: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<(u16, Vec<u8>), ClientError> {
    let mut response = result.map_err(|error| ClientError::Transport(error.to_string()))?;
    let status = response.status().as_u16();
    let bytes = response
        .body_mut()
        .with_config()
        .limit(MAX_BODY_BYTES as u64)
        .read_to_vec()
        .map_err(|error| {
            ClientError::Transport(format!(
                "response body exceeds {} MiB or cannot be read: {error}",
                MAX_BODY_BYTES / 1024 / 1024
            ))
        })?;
    Ok((status, bytes))
}

/// Rust and TypeScript answer `{code,error:string}`; accept a nested code/message error too.
pub(crate) fn server_error(status: u16, bytes: &[u8]) -> ClientError {
    let value: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
    let error = value.get("error");
    let code = value
        .get("code")
        .or_else(|| error.and_then(|error| error.get("code")))
        .and_then(Value::as_str)
        .unwrap_or("http_error")
        .to_string();
    let message = error
        .and_then(|error| {
            error
                .as_str()
                .or_else(|| error.get("message").and_then(Value::as_str))
        })
        .map(str::to_string)
        .unwrap_or_else(|| format!("Server returned HTTP {status}"));
    ClientError::Http {
        status,
        code,
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_recorded_error_shapes_decode() {
        for (body, expected) in [
            (
                r#"{"code":"request_resolved","error":"already answered"}"#,
                "already answered",
            ),
            (
                r#"{"error":{"code":"invalid_request","message":"bad input"}}"#,
                "bad input",
            ),
        ] {
            let error = server_error(409, body.as_bytes());
            assert!(
                matches!(error, ClientError::Http { status: 409, code: _, message } if message == expected)
            );
        }
    }

    #[test]
    fn header_values_never_appear_in_debug_or_refusals() {
        let builder =
            Client::builder("http://127.0.0.1:4783/").with_header("Cookie", "awui=secret-value");
        assert!(!format!("{builder:?}").contains("secret-value"));
        assert!(!format!("{:?}", builder.clone().build()).contains("secret-value"));
        let error = builder
            .with_header("Cookie", "bad\nsecret-value")
            .build()
            .unwrap_err();
        assert!(!error.to_string().contains("secret-value"));
    }

    #[test]
    fn file_query_keeps_ampersands_inside_the_path_value() {
        assert_eq!(query_value("src/a&b.txt"), "src%2Fa%26b.txt");
    }

    #[test]
    fn file_reads_stay_in_the_projects_routes_and_decode_source() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let server = TcpListener::bind("127.0.0.1:0").expect("test listener");
        let addr = server.local_addr().expect("test address");
        let receive = std::thread::spawn(move || {
            for expected in ["/api/workspaces/proj%2Fone/files?q=a%26b", "/api/workspaces/proj%2Fone/file?path=src%2Fa%26b.txt"] {
                let (mut socket, _) = server.accept().expect("request");
                let mut data = [0; 1024];
                let n = socket.read(&mut data).expect("route");
                let text = String::from_utf8_lossy(&data[..n]);
                assert!(text.starts_with("GET "), "the getter uses the project's GET route: {text}");
                assert!(text.split_whitespace().nth(1).is_some_and(|route| route == expected), "the actual path is preserved: {text}");
                let body = r#"{"path":"src/a&b.txt","binary":false,"truncated":false,"size":3,"lines":1,"text":"fn x()"}"#;
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).expect("response");
            }
        });
        let client = Client::new(format!("http://{addr}")).expect("test client");
        let files = client.project_files("proj/one", "a&b").expect("list");
        let source = client.project_file("proj/one", "src/a&b.txt").expect("source");
        assert_eq!(source["text"], "fn x()");
        assert_eq!(files["path"], "src/a&b.txt");
        receive.join().expect("two requests checked");
    }

    #[test]
    fn server_ids_and_origins_cannot_escape_their_contract() {
        assert_eq!(path_segment("abc/?next=1#x"), "abc%2F%3Fnext%3D1%23x");
        assert!(valid_base("http://127.0.0.1:4783/").is_ok());
        assert!(valid_base("127.0.0.1:4783").is_err());
        assert!(valid_base("http://127.0.0.1:4783/api").is_err());
        assert!(valid_base("http://127.0.0.1:4783/?x=1").is_err());
        assert!(valid_base("http://127.0.0.1:4783/#other").is_err());
    }
}
