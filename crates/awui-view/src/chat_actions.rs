//! The portable decisions behind a side pane's chat actions, from `src/web/chat-actions.ts`.
//! Side-chat commands take priority over ordinary sends. App commands are ignored when their
//! input carries images or attachments, or uses a non-normal send mode. Actual HTTP, encoding,
//! idempotency keys, callbacks, and error display remain the caller's transport responsibility.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One recognized app command and its argument.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppCommand {
    pub name: String,
    pub arg: String,
}

fn command(text: &str) -> Option<(String, String)> {
    let trimmed = text.trim();
    if !trimmed.starts_with('/') { return None; }
    let mut parts = trimmed[1..].splitn(2, char::is_whitespace);
    let name = parts.next().unwrap_or_default();
    if name.is_empty() { return None; }
    Some((name.into(), parts.next().unwrap_or_default().trim().into()))
}

/// `/btw` or `/side`, with a multiline question kept whole. A bare command reopens the latest side chat.
pub fn side_command(text: &str) -> Option<AppCommand> {
    let (name, arg) = command(text)?;
    matches!(name.as_str(), "btw" | "side").then_some(AppCommand { name, arg })
}

/// One of the app's own commands. A side-chat command never matches here; `side_command` handles it first.
pub fn app_command(text: &str) -> Option<AppCommand> {
    let (name, arg) = command(text)?;
    if matches!(name.as_str(), "btw" | "side") || !matches!(name.as_str(), "new" | "compact" | "rename") { return None; }
    Some(AppCommand { name, arg })
}

/// Inputs that gate the side and command sends.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ActionInput {
    pub text: String,
    pub mode: String,
    pub images: Vec<Value>,
    pub attachments: Vec<String>,
    pub compact_first: bool,
    /// Whether the chat is already a side chat. Side chats cannot nest.
    pub side: bool,
    /// Whether this pane can show an opened side chat.
    pub on_side_opened: bool,
}

/// A pure action outcome with the request body or an explicit refusal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ActionOutcome {
    Side {
        question: Option<String>,
        error: Option<String>,
        /// True when the transport opens the side chat, even if this pane cannot show it.
        opened: bool,
    },
    Compact { instructions: Option<String> },
    Rename { name: String },
    Message { body: Value },
    NoOp { error: Option<String> },
}

/// Choose the action for one supplied send, including the exact text of a local refusal.
pub fn action_for_send(input: &ActionInput) -> ActionOutcome {
    if let Some(side) = side_command(&input.text) {
        // A bare command reopens a side chat, which would leave what is attached unsent.
        if side.arg.is_empty() && !(input.images.is_empty() && input.attachments.is_empty()) { return ActionOutcome::Side { question: None, error: Some("Write a question to go with the attachment: /btw <question>.".into()), opened: false }; }
        if input.side { return ActionOutcome::Side { question: None, error: Some("Side chats cannot start inside a side chat.".into()), opened: false }; }
        if !input.on_side_opened { return ActionOutcome::Side { question: None, error: Some("The side chat opened, but this pane cannot show it.".into()), opened: true }; }
        return ActionOutcome::Side { question: (!side.arg.is_empty()).then_some(side.arg), error: None, opened: true };
    }
    let command = (input.mode == "normal" && input.images.is_empty() && input.attachments.is_empty()).then(|| app_command(&input.text)).flatten();
    match command {
        Some(command) if command.name == "compact" => ActionOutcome::Compact { instructions: (!command.arg.is_empty()).then_some(command.arg) },
        Some(command) if command.name == "rename" && !command.arg.is_empty() => ActionOutcome::Rename { name: command.arg },
        Some(_) => ActionOutcome::NoOp { error: None },
        None => ActionOutcome::Message { body: message_body(input) },
    }
}

fn message_body(input: &ActionInput) -> Value {
    let mut body = attachment_fields(&input.images, &input.attachments);
    body.insert("text".into(), json!(input.text));
    body.insert("mode".into(), json!(input.mode));
    if input.compact_first { body.insert("compactFirst".into(), Value::Bool(true)); }
    Value::Object(body)
}

/// The images and parked pastes of a message or a side question, as its request carries them; none adds nothing.
pub fn attachment_fields(images: &[Value], attachments: &[String]) -> serde_json::Map<String, Value> {
    let mut fields = serde_json::Map::new();
    if !images.is_empty() { fields.insert("images".into(), json!(images)); }
    if !attachments.is_empty() { fields.insert("attachments".into(), attachments.iter().map(|id| json!({"id":id})).collect()); }
    fields
}

/// The optimistic status before an abort is acknowledged. An idle chat stays idle.
pub fn stop_state(chat: &Value) -> Value {
    if chat["chatId"].as_str().is_some() && chat["status"].as_str() != Some("idle") {
        let mut next = chat.clone();
        next["status"] = Value::String("stopping".into());
        next
    } else { chat.clone() }
}

/// Resolve one pending request card locally after a conflicting answer was made elsewhere.
pub fn resolve_answer_conflict(chat: &Value, request_id: &str) -> Value {
    let mut next = chat.clone();
    next["pending"] = Value::Array(next["pending"].as_array().unwrap_or(&vec![]).iter().filter(|request| request["id"].as_str() != Some(request_id)).cloned().collect());
    next
}

/// A handoff body, with an empty draft omitted after trimming whitespace-only drafts.
pub fn handoff_body(harness: &str, draft: &str, options: &Value) -> Value {
    let writer = options.get("writer").filter(|writer| !writer.is_null());
    let how = if writer.is_some() { "summary" } else { options["how"].as_str().unwrap_or_default() };
    let mut body = json!({ "harness": harness, "how": how });
    if writer.is_none() && how == "copy" { body["whole"] = Value::Bool(true); }
    if options["model"].as_str().is_some_and(|model| !model.is_empty()) { body["model"] = options["model"].clone(); }
    if let Some(writer) = writer { body["writer"] = writer.clone(); }
    if !draft.trim().is_empty() { body["prompt"] = Value::String(draft.into()); }
    body
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(text: &str) -> ActionInput { ActionInput { text: text.into(), mode: "normal".into(), images: vec![], attachments: vec![], compact_first: false, side: false, on_side_opened: true } }

    #[test]
    fn commands_recognize_only_real_forms() {
        assert_eq!(side_command("  /btw why is it slow?  ").unwrap().arg, "why is it slow?");
        assert_eq!(side_command("/side").unwrap().name, "side");
        assert_eq!(side_command("/side second\nline").unwrap().arg, "second\nline");
        assert_eq!(side_command("/not-side"), None);
        assert_eq!(app_command("/compact keep the API notes"), Some(AppCommand { name: "compact".into(), arg: "keep the API notes".into() }));
        assert_eq!(app_command("/compact"), Some(AppCommand { name: "compact".into(), arg: String::new() }));
        assert_eq!(app_command("/rename new title"), Some(AppCommand { name: "rename".into(), arg: "new title".into() }));
        assert_eq!(app_command("/btw question"), None);
        assert_eq!(app_command("/unknown"), None);
    }

    #[test]
    fn side_chats_need_a_question_for_an_attachment_and_refuse_nesting() {
        let with_image = |text: &str| ActionInput { images: vec![json!({"mimeType":"image/png"})], ..input(text) };
        assert!(matches!(action_for_send(&with_image("/btw ask")), ActionOutcome::Side { question: Some(question), error: None, .. } if question == "ask"));
        assert!(matches!(action_for_send(&with_image("/btw")), ActionOutcome::Side { error: Some(message), .. } if message.contains("Write a question")));
        let nested = ActionInput { side: true, ..input("/side ask") };
        assert!(matches!(action_for_send(&nested), ActionOutcome::Side { error: Some(message), .. } if message.contains("cannot start inside")));
        assert_eq!(action_for_send(&ActionInput { on_side_opened: false, ..input("/btw") }), ActionOutcome::Side { question: None, error: Some("The side chat opened, but this pane cannot show it.".into()), opened: true });
        assert_eq!(action_for_send(&input("/btw multi\nlines")), ActionOutcome::Side { question: Some("multi\nlines".into()), error: None, opened: true });
    }

    #[test]
    fn command_and_message_bodies_respect_mode_and_attachments() {
        assert!(matches!(action_for_send(&input("/compact focus here")), ActionOutcome::Compact { instructions: Some(focus) } if focus == "focus here"));
        assert!(matches!(action_for_send(&input("/compact")), ActionOutcome::Compact { instructions: None }));
        assert!(matches!(action_for_send(&input("/rename work")), ActionOutcome::Rename { name } if name == "work"));
        assert!(matches!(action_for_send(&input("/new")), ActionOutcome::NoOp { error: None }));
        let mut input = input("/compact not a command");
        input.mode = "steer".into();
        assert!(matches!(action_for_send(&input), ActionOutcome::Message { body } if body["mode"] == "steer"));
        input.mode = "normal".into();
        input.images.push(json!({"mimeType":"image/png"}));
        input.attachments.push("paste-1".into());
        input.compact_first = true;
        assert!(matches!(action_for_send(&input), ActionOutcome::Message { body } if body["attachments"][0]["id"] == "paste-1" && body["compactFirst"] == true && body["images"].is_array()));
    }

    #[test]
    fn stop_only_changes_a_running_chat_and_conflicts_remove_one_request() {
        let chat = json!({"chatId":"chat","status":"running","pending":[{"id":"a"},{"id":"b"}]});
        assert_eq!(stop_state(&chat)["status"], "stopping");
        assert_eq!(stop_state(&json!({"chatId":"chat","status":"idle"}))["status"], "idle");
        assert_eq!(resolve_answer_conflict(&chat, "a")["pending"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn handoff_body_trims_only_empty_drafts_and_writer_implies_summary() {
        let options = json!({"how":"copy","model":"m"});
        assert_eq!(handoff_body("claude", " ", &options), json!({"harness":"claude","how":"copy","whole":true,"model":"m"}));
        assert_eq!(handoff_body("claude", "continue", &json!({"how":"copy","writer":{}})), json!({"harness":"claude","how":"summary","writer":{},"prompt":"continue"}));
    }
}
