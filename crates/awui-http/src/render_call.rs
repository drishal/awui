//! The render tool pair's server-side routes: `GET /api/render/tools` serves the
//! checked-in catalogue verbatim and `POST /api/render/call` validates one
//! render_html or browser_action call, stores the page and builds the same
//! `{ok, text, data, code?}` envelope as `src/server/render-call.ts`. Both sit
//! behind the normal auth/trust gate and authenticate the chat's render token.
use std::sync::Arc;

use awui_harness::chats::Chat;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::app::{AppState, error_response, object_body, render_token_chat};
use crate::render_tools::{BROWSER_ACTION_TOOL_NAME, DEFAULT_HEIGHT, RENDER_MARKER, RENDER_TOOL_NAME, html_render_title};

fn invalid_request(message: &str) -> Response {
    error_response(StatusCode::BAD_REQUEST, "invalid_request", message, None)
}

fn render_caller(state: &AppState, req: &Request) -> Result<Arc<Chat>, Response> {
    let token = req.headers().get("x-awui-render-token").and_then(|value| value.to_str().ok()).unwrap_or("");
    if token.is_empty() {
        return Err(error_response(StatusCode::FORBIDDEN, "bad_render_token", "Not a live chat's render token", None));
    }
    render_token_chat(state, token)
        .ok_or_else(|| error_response(StatusCode::FORBIDDEN, "bad_render_token", "Not a live chat's render token", None))
}

/// `GET /api/render/tools`: the same bytes TypeScript's JSON.stringify produced.
pub async fn tools(State(state): State<AppState>, req: Request) -> Response {
    if let Err(refusal) = render_caller(&state, &req) {
        return refusal;
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(crate::render_tools::CATALOGUE_JSON))
        .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Internal error", None))
}

/// The render_html success envelope, shared by the route and its golden test.
pub(crate) fn render_outcome(chat_id: &str, reference: &Value) -> Value {
    let title = reference.get("title").and_then(Value::as_str).unwrap_or("HTML");
    let marker_ref = serde_json::to_string(reference).unwrap_or_default();
    let text = format!("Rendered \"{title}\" into the chat. The page is above; do not describe or restate it in your reply.\n{RENDER_MARKER} {marker_ref}");
    let url = format!("/api/chats/{chat_id}/html-render/{}", reference.get("id").and_then(Value::as_str).unwrap_or(""));
    json!({"ok": true, "text": text, "data": {"htmlRender": reference.clone(), "url": url}})
}

/// `POST /api/render/call`: one tool call from a harness child.
pub async fn call(State(state): State<AppState>, req: Request) -> Response {
    let chat = match render_caller(&state, &req) {
        Ok(chat) => chat,
        Err(refusal) => return refusal,
    };
    let body = match object_body(req, 600 * 1024).await {
        Ok(body) => body,
        Err(response) => return response,
    };
    let (tool, args) = match parse_envelope(&body) {
        Ok(parsed) => parsed,
        Err(response) => return response,
    };
    if tool == RENDER_TOOL_NAME {
        return render_html_call(&state, &chat, &args).await;
    }
    if tool == BROWSER_ACTION_TOOL_NAME {
        return browser_action_call(&state, &chat, &args).await;
    }
    invalid_request("Invalid option: expected one of \"render_html\"|\"browser_action\"")
}

/// `renderCallSchema`: a strict `{ tool, args? }` object; an absent or null args is `{}`.
fn parse_envelope(body: &Value) -> Result<(String, Value), Response> {
    let empty = serde_json::Map::new();
    let object = match body {
        Value::Null => &empty,
        Value::Object(object) => object,
        _ => return Err(invalid_request("Expected an object body")),
    };
    if let Some(extra) = object.keys().find(|key| !matches!(key.as_str(), "tool" | "args")) {
        return Err(invalid_request(&format!("Unrecognized key: {extra}")));
    }
    let tool = object.get("tool").and_then(Value::as_str).unwrap_or("");
    if !matches!(tool, RENDER_TOOL_NAME | BROWSER_ACTION_TOOL_NAME) {
        return Err(invalid_request("Invalid option: expected one of \"render_html\"|\"browser_action\""));
    }
    let args = match object.get("args") {
        None | Some(Value::Null) => json!({}),
        Some(value) => value.clone(),
    };
    Ok((tool.to_string(), args))
}

async fn render_html_call(state: &AppState, chat: &Arc<Chat>, args: &Value) -> Response {
    let Some(object) = args.as_object() else {
        return invalid_request("Invalid input: expected an object");
    };
    let html = match object.get("html") {
        None => String::new(),
        Some(Value::String(html)) => html.clone(),
        Some(_) => return invalid_request("Invalid input: expected string"),
    };
    let title = match object.get("title") {
        None => None,
        Some(Value::String(title)) => Some(title.clone()),
        Some(_) => return invalid_request("Invalid input: expected string"),
    };
    let height = match object.get("height") {
        None => None,
        Some(Value::Number(number)) => match number.as_f64().filter(|height| height.is_finite()) {
            Some(height) => Some(height),
            None => return invalid_request("Invalid input: expected number"),
        },
        Some(_) => return invalid_request("Invalid input: expected number"),
    };
    if html.trim().is_empty() {
        return axum::Json(json!({"ok": false, "code": "bad_render", "text": "html is empty: pass a complete HTML document"})).into_response();
    }
    let bytes = html.len();
    let limit = crate::html_render::MAX_BYTES;
    if bytes > limit {
        let kb = (bytes as f64 / 1024.0).round() as u64;
        return axum::Json(json!({"ok": false, "code": "bad_render", "text": format!("html is {kb} KB; the limit is {} KB", limit / 1024)})).into_response();
    }
    let title = html_render_title(title.as_deref());
    let height = height.map(awui_view::rendered_page::clamp_height).unwrap_or(DEFAULT_HEIGHT);
    let saved = match crate::html_render::save(&state.config().state_dir, &html, &title, height) {
        Ok(saved) => saved,
        Err(_) => return axum::Json(json!({"ok": false, "code": "bad_render", "text": "Empty or oversized HTML document"})).into_response(),
    };
    let reference = json!({
        "id": saved.get("id").cloned().unwrap_or(Value::Null),
        "title": saved.get("title").cloned().unwrap_or(Value::Null),
        "height": saved.get("height").cloned().unwrap_or(Value::Null),
    });
    if let Some((bot_id, _, _)) = chat.bot_identity() {
        let owner = crate::pinned_pages::Owner { kind: crate::pinned_pages::OwnerKind::Bot, id: bot_id };
        if let Err(error) = state.pages().add(&owner, reference.clone(), "chat", crate::security::now_ms(), true).await {
            eprintln!("awui pages: page version could not be saved: {}", error.message);
        }
    }
    axum::Json(render_outcome(&chat.chat_id, &reference)).into_response()
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn allowed_theme_variable(key: &str) -> bool {
    matches!(
        key,
        "--bg" | "--surface" | "--surface-2" | "--border" | "--text" | "--text-2" | "--muted" | "--accent" | "--accent-fg" | "--accent-hover" | "--link" | "--danger" | "--warn" | "--ok" | "--info" | "--orange" | "--thinking" | "--font-sans" | "--font-mono"
    )
}

fn validate_selector(value: &Value) -> Result<Value, Response> {
    let text = value.as_str().ok_or_else(|| invalid_request("selector: expected a string"))?.trim();
    if text.is_empty() || utf16_len(text) > 512 {
        return Err(invalid_request("selector: 1-512 characters are required for this action"));
    }
    Ok(json!(text))
}

fn validate_theme(value: &Value) -> Result<(), Response> {
    let theme = value
        .as_object()
        .filter(|theme| theme.keys().all(|key| matches!(key.as_str(), "appearance" | "variables")))
        .ok_or_else(|| invalid_request("theme: appearance and variables are required"))?;
    if !matches!(theme.get("appearance").and_then(Value::as_str), Some("light" | "dark")) {
        return Err(invalid_request("theme: appearance must be dark or light"));
    }
    let Some(variables) = theme.get("variables").and_then(Value::as_object) else {
        return Err(invalid_request("theme: appearance and bounded variables are required"));
    };
    for (key, value) in variables {
        if !allowed_theme_variable(key) {
            return Err(invalid_request("theme: an unknown CSS variable"));
        }
        let Some(text) = value.as_str() else {
            return Err(invalid_request("theme: values must be strings"));
        };
        if utf16_len(text) > 128 {
            return Err(invalid_request("theme: values are at most 128 characters"));
        }
    }
    Ok(())
}

/// `renderActionSchema`: strict per-action fields, trimmed selectors and bounded theme.
fn validate_action(raw: &Value) -> Result<Value, Response> {
    let object = raw.as_object().ok_or_else(|| invalid_request("Invalid input: expected an object"))?;
    let action = object
        .get("action")
        .and_then(Value::as_str)
        .filter(|action| matches!(*action, "snapshot" | "click" | "fill" | "scroll" | "screenshot" | "close"))
        .ok_or_else(|| invalid_request("action: a known page action is required"))?;
    let render_id = object
        .get("renderId")
        .and_then(Value::as_str)
        .filter(|id| crate::html_render::is_render_id(id))
        .ok_or_else(|| invalid_request("renderId: a stored page id is required"))?;
    let allowed: &[&str] = match action {
        "snapshot" => &["renderId", "action", "selector", "theme"],
        "click" => &["renderId", "action", "selector"],
        "fill" => &["renderId", "action", "selector", "value"],
        "scroll" => &["renderId", "action", "amount"],
        "screenshot" => &["renderId", "action", "theme"],
        _ => &["renderId", "action"],
    };
    if let Some(extra) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(invalid_request(&format!("Unrecognized key: {extra}")));
    }
    let mut normalized = serde_json::Map::new();
    normalized.insert("renderId".into(), json!(render_id));
    normalized.insert("action".into(), json!(action));
    match action {
        "snapshot" => {
            if let Some(selector) = object.get("selector") {
                normalized.insert("selector".into(), validate_selector(selector)?);
            }
            if let Some(theme) = object.get("theme") {
                validate_theme(theme)?;
                normalized.insert("theme".into(), theme.clone());
            }
        }
        "click" => {
            let selector = object.get("selector").ok_or_else(|| invalid_request("selector: required"))?;
            normalized.insert("selector".into(), validate_selector(selector)?);
        }
        "fill" => {
            let selector = object.get("selector").ok_or_else(|| invalid_request("selector: required"))?;
            normalized.insert("selector".into(), validate_selector(selector)?);
            let Some(value) = object.get("value") else {
                return Err(invalid_request("value: required"));
            };
            let text = value.as_str().ok_or_else(|| invalid_request("value: expected a string"))?;
            if utf16_len(text) > 4096 {
                return Err(invalid_request("value: at most 4096 characters"));
            }
            normalized.insert("value".into(), json!(text));
        }
        "scroll" => {
            let amount = object.get("amount").ok_or_else(|| invalid_request("amount: required"))?;
            let integer = amount
                .as_i64()
                .or_else(|| amount.as_f64().filter(|value| value.is_finite() && value.fract() == 0.0).map(|value| value as i64))
                .filter(|value| (-10_000..=10_000).contains(value))
                .ok_or_else(|| invalid_request("amount: an integer from -10000 to 10000"))?;
            normalized.insert("amount".into(), json!(integer));
        }
        "screenshot" => {
            if let Some(theme) = object.get("theme") {
                validate_theme(theme)?;
                normalized.insert("theme".into(), theme.clone());
            }
        }
        _ => {}
    }
    Ok(Value::Object(normalized))
}

fn driver_refusal(error: crate::render_browser::DriverError) -> Response {
    error_response(error.status, error.code, &error.message, None)
}

async fn browser_action_call(state: &AppState, chat: &Arc<Chat>, args: &Value) -> Response {
    if chat.bot_identity().is_some() || chat.side_meta().is_some() {
        return error_response(StatusCode::FORBIDDEN, "bad_render_token", "Not this chat's render token", None);
    }
    let input = match validate_action(args) {
        Ok(input) => input,
        Err(response) => return response,
    };
    let render_id = input.get("renderId").and_then(Value::as_str).unwrap_or("").to_string();
    if !chat.items().into_iter().any(|item| item["kind"] == "tool" && item["htmlRender"]["id"].as_str() == Some(render_id.as_str())) {
        return error_response(StatusCode::NOT_FOUND, "render_missing", "The supplied chat did not publish this page", None);
    }
    let action = input.get("action").and_then(Value::as_str).unwrap_or("").to_string();
    let state_dir = state.config().state_dir.clone();
    let answer = if action == "close" {
        match crate::render_browser::close_page(&state_dir, &chat.chat_id, &render_id).await {
            Ok(()) => json!({"renderId": render_id, "action": "close", "elements": [], "console": []}),
            Err(error) => return driver_refusal(error),
        }
    } else {
        let Some(html) = crate::render_browser::read_page(&state_dir, &render_id) else {
            return error_response(StatusCode::NOT_FOUND, "render_missing", "The agent's saved page could not be found", None);
        };
        let request = crate::render_browser::ActionRequest { chat_id: &chat.chat_id, render_id: &render_id, input: &input, html: &html };
        let report = match crate::render_browser::action(&state_dir, request).await {
            Ok(report) => report,
            Err(error) => return driver_refusal(error),
        };
        let mut answer = json!({"renderId": render_id, "action": action, "elements": report.elements, "console": report.console});
        if let Some(image) = report.image_base64.as_deref().and_then(crate::render_browser::remember_png) {
            answer["image"] = json!({"id": image["id"], "url": format!("/api/images/{}", image["id"].as_str().unwrap_or(""))});
        }
        answer
    };
    let text = serde_json::to_string(&answer).unwrap_or_default();
    axum::Json(json!({"ok": true, "text": text, "data": answer})).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_render_result_matches_the_typescript_fixture() {
        let fixture: Value = serde_json::from_str(include_str!("../tests/fixtures/render-result.json")).unwrap();
        let chat_id = fixture["chatId"].as_str().unwrap();
        let page = &fixture["page"];
        assert_eq!(render_outcome(chat_id, page), fixture["outcome"]);
    }

    #[test]
    fn action_schema_trims_selectors_and_refuses_foreign_fields_and_themes() {
        let id = "0123456789abcdef0123456789abcdef";
        let snapshot = validate_action(&json!({"action": "snapshot", "renderId": id, "selector": "  #go  ", "theme": {"appearance": "dark", "variables": {"--bg": "#000"}}})).unwrap();
        assert_eq!(snapshot["selector"], "#go");
        assert_eq!(snapshot["theme"]["variables"]["--bg"], "#000");
        assert!(validate_action(&json!({"action": "click", "renderId": id, "selector": "#go", "theme": {"appearance": "dark", "variables": {}}})).is_err());
        assert!(validate_action(&json!({"action": "click", "renderId": id, "selector": "#go", "amount": 4})).is_err());
        assert!(validate_action(&json!({"action": "scroll", "renderId": id, "amount": 10001})).is_err());
        assert!(validate_action(&json!({"action": "fill", "renderId": id, "selector": "#x", "value": "ok"})).is_ok());
        assert!(validate_action(&json!({"action": "snapshot", "renderId": id, "theme": {"appearance": "dark", "variables": {"--evil": "red"}}})).is_err());
        assert!(validate_action(&json!({"action": "close", "renderId": "not-a-page"})).is_err());
    }
}
