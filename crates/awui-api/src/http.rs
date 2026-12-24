//! Requests and bounded responses as data; a transport owns the origin and all I/O.
//! Error shapes and limits match the blocking client that this replaces on native clients.
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::io::Read as _;
use thiserror::Error;

pub const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
pub const IDEMPOTENCY_HEADER: &str = "Idempotency-Key";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method { Get, Post, Put, Patch, Delete }

impl std::fmt::Display for Method {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self { Self::Get => "GET", Self::Post => "POST", Self::Put => "PUT", Self::Patch => "PATCH", Self::Delete => "DELETE" })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Req {
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Option<String>,
}

impl Req {
    pub fn get(path: impl Into<String>) -> Self {
        Self { method: Method::Get, path: path.into(), query: Vec::new(), body: None }
    }

    pub fn json(method: Method, path: impl Into<String>, body: &(impl Serialize + ?Sized)) -> Result<Self, ApiError> {
        Ok(Self { method, path: path.into(), query: Vec::new(), body: Some(json_body(body)?) })
    }
    /// A body-free DELETE is different from a DELETE whose contract requires an empty JSON object.
    pub fn delete(path: impl Into<String>) -> Self {
        Self { method: Method::Delete, path: path.into(), query: Vec::new(), body: None }
    }

    pub fn with_query(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.query.push((name.into(), value.into()));
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// A request whose body is raw bytes rather than a JSON document (the project upload route).
/// Kept separate from `Req` so the shared JSON request ABI stays unchanged; the transport
/// writes `body` unchanged under `content_type`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawReq {
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub content_type: String,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseBounds {
    pub status: u16,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ApiError {
    #[error("HTTP {status}: {code}: {message}")]
    Http { status: u16, code: String, message: String },
    #[error("cannot reach the awui server: {0}")]
    Transport(String),
    #[error("response could not be decoded: {0}")]
    Decode(String),
}

pub fn json_body(body: &(impl Serialize + ?Sized)) -> Result<String, ApiError> {
    serde_json::to_string(body).map_err(|error| ApiError::Decode(format!("request could not be encoded: {error}")))
}

pub fn decode<T: DeserializeOwned>(response: Response) -> Result<T, ApiError> {
    if !(200..300).contains(&response.status) { return Err(server_error(response.status, &response.body)); }
    serde_json::from_slice(&response.body).map_err(|error| ApiError::Decode(error.to_string()))
}

/// Read at most one byte over the response bound rather than allocating a promised large body.
pub fn read_bounded(reader: impl std::io::Read, limit: usize) -> Result<Vec<u8>, ApiError> {
    let mut reader = reader.take(limit as u64 + 1);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).map_err(|error| ApiError::Transport(error.to_string()))?;
    if bytes.len() > limit { return Err(ApiError::Decode(format!("response exceeds {} MiB", limit / 1024 / 1024))); }
    Ok(bytes)
}

/// Both server implementations answer `{code,error:string}` or a nested `{error:{code,message}}`.
pub fn server_error(status: u16, bytes: &[u8]) -> ApiError {
    let value: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
    let error = value.get("error");
    let code = value.get("code").or_else(|| error.and_then(|error| error.get("code"))).and_then(Value::as_str).unwrap_or("http_error").to_string();
    let message = error.and_then(|error| error.as_str().or_else(|| error.get("message").and_then(Value::as_str)))
        .map(str::to_string).unwrap_or_else(|| format!("Server returned HTTP {status}"));
    ApiError::Http { status, code, message }
}

/// Escape an opaque server id so it cannot add a query, fragment or another route.
pub fn path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') { out.push(char::from(byte)); }
        else { out.push_str(&format!("%{byte:02X}")); }
    }
    out
}

pub fn validate_header(name: &str, value: &str) -> Result<(), ApiError> {
    let name_ok = !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte));
    let value_ok = !value.bytes().any(|byte| matches!(byte, b'\r' | b'\n' | 0));
    if name_ok && value_ok { Ok(()) }
    else { Err(ApiError::Transport("invalid authentication or idempotency header".into())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_errors_and_bounds_decode() {
        for (body, expected) in [(r#"{"code":"request_resolved","error":"already answered"}"#, "already answered"), (r#"{"error":{"code":"invalid_request","message":"bad input"}}"#, "bad input")] {
            assert!(matches!(server_error(409, body.as_bytes()), ApiError::Http { status: 409, code: _, message } if message == expected));
        }
        let response: Value = decode(Response { status: 200, body: br#"{"ok":true}"#.to_vec() }).unwrap();
        assert_eq!(response["ok"], true);
        assert!(read_bounded("over".as_bytes(), 3).is_err());
        assert!(validate_header("Cookie", "bad\nsecret").unwrap_err().to_string().contains("invalid"));
    }

    #[test]
    fn requests_are_data_and_ids_cannot_escape() {
        let req = Req::json(Method::Post, format!("/api/chats/{}/messages", path_segment("a/b?c#")), &serde_json::json!({"text":"hello"})).unwrap().with_query("z", "1");
        assert_eq!(req.path, "/api/chats/a%2Fb%3Fc%23/messages");
        assert_eq!(req.body.as_deref(), Some(r#"{"text":"hello"}"#));
        assert_eq!(req.query, [("z".into(), "1".into())]);
    }
    #[test]
    fn the_fallback_route_and_typed_notice_match_the_server_contract() {
        let req = crate::endpoints::fallback("chat/one", "fallback:limit/1", "handoff").expect("request");
        assert_eq!(req.method, crate::Method::Post);
        assert_eq!(req.path, "/api/chats/chat%2Fone/fallback");
        assert_eq!(req.body.as_deref(), Some(r#"{"id":"fallback:limit/1","action":"handoff"}"#));
        let notice: crate::NoticeItem = serde_json::from_value(serde_json::json!({"kind":"notice","id":"fallback:limit","level":"info","text":"Usage limit reached","ambient":true,"fallback":{"target":"Claude","resetsAt":12345}})).unwrap();
        assert_eq!(notice.fallback.as_ref().map(|offer| offer.target.as_str()), Some("Claude"));
        assert_eq!(notice.fallback.and_then(|offer| offer.resets_at), Some(12345));
    }
}
