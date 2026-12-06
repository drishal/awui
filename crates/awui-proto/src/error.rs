//! The one error body every failed route sends (`ChatError`'s answer):
//! `{ error, code }`, plus optional route details.
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ErrorBody<'a> {
    pub error: &'a str,
    pub code: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

impl<'a> ErrorBody<'a> {
    pub fn new(code: &'a str, error: &'a str) -> Self {
        Self {
            error,
            code,
            details: None,
        }
    }
}
