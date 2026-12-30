//! `src/web/chat-actions.ts` portable decisions against `awui_view::chat_actions`.
mod common;
use awui_view::chat_actions::{self, ActionInput};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn chat_actions_answers_as_the_web_does() {
    check("chat-actions", |fun, args| {
        Some(match fun {
            "send" => {
                let mut input = args.get(1).map(|_| arg::<ActionInput>(args, 1)).unwrap_or_default();
                input.text = str(args, 0).into();
                match input.mode.as_str() { "" => input.mode = "normal".into(), _ => {} }
                input.on_side_opened = args.get(1).and_then(|value| value.get("canOpenSide")).and_then(serde_json::Value::as_bool).unwrap_or(true);
                match chat_actions::action_for_send(&input) {
                    chat_actions::ActionOutcome::Side { question, error, opened } => json!({"ok":opened,"requests":if !opened { vec![] } else if let Some(question) = question { let mut body = chat_actions::attachment_fields(&input.images, &input.attachments); body.insert("question".into(), json!(question)); vec![json!({"path":"/api/chats/c1/side","method":"POST","body":body})] } else { vec![json!({"path":"/api/chats/c1/side","method":"POST","body":{}})] },"failures":error.clone().into_iter().collect::<Vec<_>>(),"replacements":if error.is_none() { vec!["side"] } else { vec![] }}),
                    chat_actions::ActionOutcome::Compact { instructions } => json!({"ok":true,"requests":[{"path":"/api/chats/c1/compact","method":"POST","body":instructions.map_or_else(|| json!({}), |instructions| json!({"instructions":instructions}))}],"failures":[],"replacements":[]}),
                    chat_actions::ActionOutcome::Rename { name } => json!({"ok":true,"requests":[{"path":"/api/chats/c1/rename","method":"POST","body":{"name":name}}],"failures":[],"replacements":[]}),
                    chat_actions::ActionOutcome::Message { body } => json!({"ok":true,"requests":[{"path":"/api/chats/c1/messages","method":"POST","body":body}],"failures":[],"replacements":[]}),
                    chat_actions::ActionOutcome::NoOp { error } => json!({"ok":false,"requests":[],"failures":error.into_iter().collect::<Vec<_>>(),"replacements":[]}),
                }
            }
            "stop" => json!(chat_actions::stop_state(&json!({"chatId":"c1","status":str(args,0),"pending":[{"id":"q1"}],"items":[]}))),
            "answer" => json!(if num(args, 1) == 409.0 { chat_actions::resolve_answer_conflict(&json!({"chatId":"c1","status":"running","pending":[{"id":"q1"}],"items":[]}), str(args, 0)) } else { json!({"chatId":"c1","status":"running","pending":[{"id":"q1"}],"items":[]}) }),
            "handoff" => chat_actions::handoff_body("claude", str(args, 0), &json!({"how":str(args,1),"model":args.get(2).cloned().unwrap_or(serde_json::Value::Null),"writer":args.get(3).cloned().unwrap_or(serde_json::Value::Null)})),
            "sideCommand" => json!(chat_actions::side_command(str(args, 0))),
            "appCommand" => json!(chat_actions::app_command(str(args, 0))),
            _ => return None,
        })
    });
}
