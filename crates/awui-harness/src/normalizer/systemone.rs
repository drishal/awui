//! The one System One request builder and reply reader shared by all four backends.
//! Only URL, model and key differ between them. Requests name a non-browser User-Agent
//! (Command Code's edge rejects browser signatures) and deliberately never set x-cmd-zdr:
//! Jev has no zero-data-retention upstream, and that header is refused.
//!
//! This module knows no transport. Its tests therefore need no network, and the only request
//! path remains service.rs's injected transport.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::config::NormalizerBackend;

pub const SYSTEM_ONE_USER_AGENT: &str = "awui-normalizer/1";

/// Where one backend's request goes, as which model, with which key, and for how long.
#[derive(Clone)]
pub struct BackendCall {
    pub backend: NormalizerBackend,
    pub url: String,
    pub model: String,
    pub key: Option<String>,
    pub timeout_ms: u64,
    /// Whether this state leaves the machine; it selects the redaction path.
    pub remote: bool,
}

impl fmt::Debug for BackendCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackendCall")
            .field("backend", &self.backend)
            .field("url", &self.url)
            .field("model", &self.model)
            .field("has_key", &self.key.is_some())
            .field("timeout_ms", &self.timeout_ms)
            .field("remote", &self.remote)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NoulCriteria {
    #[serde(rename = "true")]
    pub yes: String,
    #[serde(rename = "false")]
    pub no: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SystemOneQuestion {
    Noul { instructions: String, criteria: NoulCriteria },
    Choice { instructions: String, criteria: BTreeMap<String, String> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemOneRequest {
    pub model: String,
    pub state: Value,
    pub questions: BTreeMap<String, SystemOneQuestion>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum SystemOneAnswer {
    Noul { noul: f64 },
    Choice {
        choice: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confidence: Option<f64>,
        probabilities: BTreeMap<String, f64>,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemOneReply {
    pub model: String,
    pub answers: BTreeMap<String, SystemOneAnswer>,
    pub usage: TokenUsage,
}

impl SystemOneReply {
    /// JSON objects in TypeScript retain the questions' insertion order. A BTreeMap gives Rust
    /// deterministic replay, so name the known answers in that same order before any others.
    pub fn answer_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        for known in ["show_test_card", "kind", "failing_test"] {
            if self.answers.contains_key(known) {
                ids.push(known.to_string());
            }
        }
        ids.extend(self.answers.keys().filter(|id| !["show_test_card", "kind", "failing_test"].contains(&id.as_str())).cloned());
        ids
    }
}

/// A request ready for transport. Headers may contain the key, so this type is not Debug-printable.
pub struct SystemOneCall {
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: SystemOneRequest,
}

pub fn build_system_one_request(call: &BackendCall, state: Value, questions: BTreeMap<String, SystemOneQuestion>) -> SystemOneCall {
    let mut headers = BTreeMap::from([
        ("content-type".to_string(), "application/json".to_string()),
        ("user-agent".to_string(), SYSTEM_ONE_USER_AGENT.to_string()),
    ]);
    // Deliberately no x-cmd-zdr: Jev has no ZDR-capable upstream and Command Code refuses it.
    if let Some(key) = &call.key {
        headers.insert("authorization".to_string(), format!("Bearer {key}"));
    }
    SystemOneCall {
        url: call.url.clone(),
        headers,
        body: SystemOneRequest { model: call.model.clone(), state, questions },
    }
}

fn finite(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|number| number.is_finite())
}

/// One answer, or None when its selected option has no probability to gate on.
fn answer_of(raw: &Value) -> Option<SystemOneAnswer> {
    let object = raw.as_object()?;
    match object.get("type").and_then(Value::as_str) {
        Some("noul") => Some(SystemOneAnswer::Noul { noul: finite(object.get("noul"))? }),
        Some("choice") => {
            let choice = object.get("choice").and_then(Value::as_str).filter(|choice| !choice.is_empty())?;
            let probabilities: BTreeMap<String, f64> = object
                .get("probabilities")
                .and_then(Value::as_object)?
                .iter()
                .filter_map(|(key, value)| finite(Some(value)).map(|probability| (key.clone(), probability)))
                .collect();
            if !probabilities.contains_key(choice) {
                return None;
            }
            Some(SystemOneAnswer::Choice {
                choice: choice.to_string(),
                confidence: finite(object.get("confidence")),
                probabilities,
            })
        }
        _ => None,
    }
}

/// A reply's own fields, or None when it carries no answers object. Workers AI's
/// `{ success, result }` envelope is unwrapped without assuming every backend wraps.
pub fn read_system_one_reply(json: &Value) -> Option<SystemOneReply> {
    let object = json.as_object()?;
    let inner = if object.get("answers").is_some_and(Value::is_object) {
        object
    } else if let Some(result) = object.get("result").and_then(Value::as_object) {
        result
    } else {
        object
    };
    let answers: BTreeMap<String, SystemOneAnswer> = inner
        .get("answers")
        .and_then(Value::as_object)?
        .iter()
        .filter_map(|(id, raw)| answer_of(raw).map(|answer| (id.clone(), answer)))
        .collect();
    let usage = inner.get("usage").and_then(Value::as_object);
    Some(SystemOneReply {
        model: inner.get("model").and_then(Value::as_str).unwrap_or("").to_string(),
        answers,
        usage: TokenUsage {
            input_tokens: usage.and_then(|usage| usage.get("input_tokens")).and_then(Value::as_u64).unwrap_or(0),
            output_tokens: usage.and_then(|usage| usage.get("output_tokens")).and_then(Value::as_u64).unwrap_or(0),
        },
    })
}

/// What a failed request may say in status. Never return the body: a provider's error
/// page can quote tool output back, just as it can echo a credential-bearing request.
pub fn reply_error_of(status: u16, body: &str) -> String {
    let lower = body.to_lowercase();
    if lower.contains("browser_signature") || lower.contains("error 1010") {
        return "blocked by the provider's edge (User-Agent); this is a client-header issue, not a key issue".to_string();
    }
    match status {
        401 | 403 => format!("HTTP {status}: the provider refused the key"),
        404 => "HTTP 404: no such model or endpoint at that URL".to_string(),
        422 => "HTTP 422: the provider refused the request's shape".to_string(),
        429 => "HTTP 429: the provider is rate limiting".to_string(),
        500..=u16::MAX => format!("HTTP {status}: the provider failed"),
        _ => format!("HTTP {status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call() -> BackendCall {
        BackendCall {
            backend: NormalizerBackend::CommandCodeJev,
            url: "https://api.commandcode.ai/provider/v1/systemone".to_string(),
            model: "typesafe/jev-1.14.0".to_string(),
            key: Some("cmd-test-key".to_string()),
            timeout_ms: 2500,
            remote: true,
        }
    }

    fn question() -> BTreeMap<String, SystemOneQuestion> {
        BTreeMap::from([(
            "show_test_card".to_string(),
            SystemOneQuestion::Noul {
                instructions: "Is this a test run?".to_string(),
                criteria: NoulCriteria { yes: "yes".to_string(), no: "no".to_string() },
            },
        )])
    }

    #[test]
    fn builds_the_one_request_with_a_non_browser_user_agent_and_no_zdr() {
        let built = build_system_one_request(&call(), json!({"tool":"Bash","output":"2 failed"}), question());
        assert_eq!(built.url, "https://api.commandcode.ai/provider/v1/systemone");
        assert_eq!(built.body.model, "typesafe/jev-1.14.0");
        assert_eq!(built.body.state["tool"], "Bash");
        assert_eq!(built.body.questions, question());
        assert_eq!(built.headers.get("authorization").map(String::as_str), Some("Bearer cmd-test-key"));
        assert_eq!(built.headers.get("user-agent").map(String::as_str), Some("awui-normalizer/1"));
        assert_eq!(built.headers.get("content-type").map(String::as_str), Some("application/json"));
        assert!(!built.headers.contains_key("x-cmd-zdr"));
    }

    #[test]
    fn local_carries_no_authorization_and_diagnostics_never_carry_a_key() {
        let mut local = call();
        local.backend = NormalizerBackend::LocalClefFlash;
        local.url = "http://127.0.0.1:8000/v1/systemone".to_string();
        local.model = "clef-flash".to_string();
        local.key = None;
        local.timeout_ms = 400;
        local.remote = false;
        let built = build_system_one_request(&local, json!({}), BTreeMap::new());
        assert!(!built.headers.contains_key("authorization"));
        assert_eq!(built.body.model, "clef-flash");
        assert!(!format!("{local:?}").contains("cmd-test-key"));
    }

    fn bare() -> Value {
        json!({
            "model":"jev-1.14.0",
            "answers": {
                "show_test_card":{"type":"noul","noul":0.88},
                "kind":{"type":"choice","choice":"test","confidence":0.91,"probabilities":{"test":0.94,"command":0.04,"other":0.02}}
            },
            "usage":{"input_tokens":1204,"output_tokens":41}
        })
    }

    #[test]
    fn reads_bare_and_wrapped_replies_without_losing_the_choice_distribution() {
        let reply = read_system_one_reply(&bare()).unwrap();
        assert_eq!(reply.model, "jev-1.14.0");
        assert_eq!(reply.usage, TokenUsage { input_tokens: 1204, output_tokens: 41 });
        assert_eq!(reply.answers["show_test_card"], SystemOneAnswer::Noul { noul: 0.88 });
        assert_eq!(
            reply.answers["kind"],
            SystemOneAnswer::Choice {
                choice: "test".to_string(),
                confidence: Some(0.91),
                probabilities: BTreeMap::from([("test".to_string(), 0.94), ("command".to_string(), 0.04), ("other".to_string(), 0.02)]),
            }
        );
        assert_eq!(reply.answer_ids(), vec!["show_test_card", "kind"]);
        let wrapped = json!({"success":true,"errors":[],"messages":[],"result":bare()});
        assert_eq!(read_system_one_reply(&wrapped).unwrap().answers["kind"], reply.answers["kind"]);
        assert!(read_system_one_reply(&json!({"success":false,"result":null})).is_none());
    }

    #[test]
    fn a_malformed_answer_is_dropped_not_thrown_or_replaced_with_zero() {
        assert!(read_system_one_reply(&Value::Null).is_none());
        assert!(read_system_one_reply(&json!("not json")).is_none());
        assert!(read_system_one_reply(&json!({"model":"jev"})).is_none());
        assert!(read_system_one_reply(&json!({"answers":{"kind":{"type":"choice","choice":"test","probabilities":{"command":0.9}}}})).unwrap().answers.get("kind").is_none());
        assert!(read_system_one_reply(&json!({"answers":{"show_test_card":{"type":"noul","noul":"yes"}}})).unwrap().answers.get("show_test_card").is_none());
        let reply = read_system_one_reply(&json!({"answers":{"other":{"type":"number","value":3},"kind":bare()["answers"]["kind"].clone()}})).unwrap();
        assert_eq!(reply.answers.keys().collect::<Vec<_>>(), vec!["kind"]);
    }

    #[test]
    fn refusal_classes_never_echo_the_provider_body() {
        assert!(reply_error_of(403, r#"{"errors":[{"code":1010,"message":"browser_signature_banned"}]}"#).contains("User-Agent"));
        assert_eq!(reply_error_of(401, "unauthorized"), "HTTP 401: the provider refused the key");
        assert_eq!(reply_error_of(404, "x"), "HTTP 404: no such model or endpoint at that URL");
        assert_eq!(reply_error_of(422, "x"), "HTTP 422: the provider refused the request's shape");
        assert_eq!(reply_error_of(429, "x"), "HTTP 429: the provider is rate limiting");
        assert_eq!(reply_error_of(500, "the tool output quoted back"), "HTTP 500: the provider failed");
        assert_eq!(reply_error_of(418, "x"), "HTTP 418");
    }
}
