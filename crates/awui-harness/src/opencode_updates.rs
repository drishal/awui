//! OpenCode's live event vocabulary as normalized chat events.
//! All session filters happen here: a specialist's step is not its parent's turn.
use serde_json::{Value, json};
use crate::types::{DeltaField, HarnessEvent, NoticeLevel, TodoItem};
use crate::opencode_messages::{usage_event, model_key, level_of};

/// Fold one event into the answer/tool/status/config items the chat reducer understands.
pub fn fold_event(event: &Value, session: &str, streamed: &mut String) -> Vec<HarnessEvent> {
    let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
    let data = event.get("data").cloned().unwrap_or(Value::Null);
    let id_of = || data.get("sessionID").and_then(Value::as_str).unwrap_or("");
    if !session.is_empty() && !id_of().is_empty() && session != id_of() { return Vec::new(); }
    if !session.is_empty() && data.get("location").and_then(Value::as_str) == Some("") { return Vec::new(); }
    match kind {
        "session.step.started" => vec![HarnessEvent::AssistantStart { model: data.get("model").and_then(model_key) }],
        "session.text.delta" => {
            let delta = data.get("delta").and_then(Value::as_str).unwrap_or("");
            if delta.is_empty() { Vec::new() } else { streamed.push_str(delta); vec![HarnessEvent::AssistantDelta { field: DeltaField::Text, delta: delta.to_string() }] }
        }
        "session.reasoning.delta" => {
            let delta = data.get("delta").and_then(Value::as_str).unwrap_or("");
            if delta.is_empty() { Vec::new() } else { vec![HarnessEvent::AssistantDelta { field: DeltaField::Thinking, delta: delta.to_string() }] }
        }
        "session.text.ended" => {
            let text = data.get("text").and_then(Value::as_str).unwrap_or("");
            streamed.clear();
            if text.is_empty() { Vec::new() } else { vec![HarnessEvent::AssistantEnd { text: text.to_string(), thinking: String::new(), error: None, usage: None }] }
        }
        "session.tool.input.started" | "session.tool.input.ended" => Vec::new(),
        "session.tool.called" => vec![HarnessEvent::ToolStart {
            tool_call_id: data.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
            name: data.get("name").and_then(Value::as_str).unwrap_or("tool").to_string(),
            args: data.get("input").cloned().unwrap_or_else(|| json!({})),
        }],
        // Progress is emitted by the connection, where the call's agent label is known.
        "session.tool.progress" => Vec::new(),
        "session.tool.success" | "session.tool.failed" => {
            let failed = kind == "session.tool.failed";
            let name = data.get("_openCodeName").or_else(||data.get("name")).and_then(Value::as_str).unwrap_or("tool");
            let raw = if failed {
                data.get("error").and_then(|error| error.get("message")).and_then(Value::as_str).unwrap_or("Tool failed").to_string()
            } else {
                data.get("content").and_then(Value::as_array).into_iter().flatten()
                    .filter_map(|part| (part.get("type").and_then(Value::as_str) == Some("text")).then(|| part.get("text").and_then(Value::as_str).unwrap_or("")))
                    .filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n")
            };
            // A completed render call carries its page on the marker line; the card shows the words.
            let marked = (!failed && crate::render_token::is_html_render_call(name, &json!({}))).then(|| crate::render_token::split_render_marker(&raw));
            let output = marked.as_ref().map(|(text, _)| text.clone()).unwrap_or_else(|| raw.clone());
            let mut details = delegation_details(&data, name, failed, &output).or_else(|| crate::opencode_messages::tool_details(data.get("metadata").unwrap_or(&Value::Null)));
            if let Some((_, Some(page))) = &marked {
                let details = details.get_or_insert_with(|| json!({}));
                details["htmlRender"] = json!(page);
            }
            vec![HarnessEvent::ToolEnd {
                tool_call_id: data.get("id").and_then(Value::as_str).unwrap_or("").to_string(), output,
                is_error: failed || data.get("metadata").and_then(|metadata| metadata.get("exit")).and_then(Value::as_i64).is_some_and(|exit| exit != 0), details,
            }]
        }
        "session.step.ended" => vec![HarnessEvent::AssistantEnd { text: String::new(), thinking: String::new(), error: None, usage: Some(usage_event(&data)) }],
        // A person's own stop fails the step as "aborted"; the interrupted run below already says it stopped.
        "session.step.failed" if data.get("error").and_then(|error| error.get("type")).and_then(Value::as_str) == Some("aborted") => Vec::new(),
        "session.step.failed" => vec![HarnessEvent::Notice { level: NoticeLevel::Error, text: data.get("error").and_then(|error| error.get("message")).and_then(Value::as_str).unwrap_or("Request failed").to_string() }],
        "session.execution.succeeded" => vec![HarnessEvent::Settled],
        "session.execution.interrupted" => vec![HarnessEvent::Notice { level: NoticeLevel::Warning, text: "Stopped".to_string() }, HarnessEvent::Settled],
        "session.execution.failed" => vec![HarnessEvent::Notice { level: NoticeLevel::Error, text: data.get("error").and_then(|error| error.get("message")).and_then(Value::as_str).unwrap_or("OpenCode's run failed").to_string() }, HarnessEvent::Settled],
        "session.compaction.started" => vec![HarnessEvent::Compacting { active: true }],
        "session.compaction.ended" => vec![HarnessEvent::Compacting { active: false }, HarnessEvent::Notice { level: NoticeLevel::Info, text: if data["reason"] == "manual" { "Compacted conversation" } else { "Compacted conversation automatically" }.to_string() }],
        "session.compaction.failed" => {
            let why = data["error"]["message"].as_str().filter(|why| !why.is_empty()).map(|why| format!(": {why}")).unwrap_or_default();
            vec![HarnessEvent::Compacting { active: false }, HarnessEvent::Notice { level: NoticeLevel::Error, text: format!("Compaction failed{why}") }]
        }
        "session.renamed" => data.get("title").and_then(Value::as_str).filter(|title| !title.is_empty()).map(|title| HarnessEvent::Title { title: title.to_string() }).into_iter().collect(),
        "session.model.selected" => data.get("model").map(|model| HarnessEvent::Config { config: json!({ "model":model_key(model), "thinkingLevel":level_of(model) }) }).into_iter().collect(),
        "session.agent.selected" => data.get("agent").and_then(Value::as_str).filter(|agent| !agent.is_empty()).map(|agent| HarnessEvent::Config { config: json!({ "agent":agent }) }).into_iter().collect(),
        _ => Vec::new(),
    }
}

/// A child session is one run. Keep its output and any reported file patches;
/// model and token figures are left to real usage events.
fn delegation_details(data: &Value, name: &str, failed: bool, output: &str) -> Option<Value> {
    if !crate::opencode_messages::is_agent_call(name) {
        return None;
    }
    let child = child(data.get("metadata"))?;
    let status = if failed {
        "failed"
    } else if data.get("metadata").and_then(|m| m.get("status")).and_then(Value::as_str).is_some_and(|s| s.contains("running")) {
        "running"
    } else {
        "done"
    };
    let mut details = crate::opencode_messages::tool_details(data.get("metadata").unwrap_or(&Value::Null))?;
    if let Some(fields) = details.as_object_mut() {
        fields.insert("results".to_string(), json!([{
            "id": child,
            "index": 0,
            "agent": data.get("_openCodeAgent").or_else(||data.get("input").and_then(|input| input.get("agent").or_else(|| input.get("subagent_type")))).and_then(Value::as_str).unwrap_or("agent"),
            "status": status,
            "output": output,
        }]));
    }
    Some(details)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subagent_result_carries_its_real_child_and_text() {
        let mut streamed = String::new();
        let event = json!({
            "type":"session.tool.success",
            "data":{"sessionID":"ses_parent","id":"call_1","name":"subagent",
                "input":{"agent":"explorer","prompt":"Read README"},
                "content":[{"type":"text","text":"Found README.md, a fake project."}],
                "metadata":{"sessionID":"ses_child","truncated":false}}
        });
        let folded = fold_event(&event, "ses_parent", &mut streamed);
        let [HarnessEvent::ToolEnd { details: Some(details),.. }] = folded.as_slice() else { panic!("one completed tool end"); };
        let run = &details["results"][0];
        assert_eq!(run["id"], "ses_child");
        assert_eq!(run["agent"], "explorer");
        assert_eq!(run["status"], "done");
        assert_eq!(run["output"], "Found README.md, a fake project.");
    }
    #[test]
    fn a_stopped_step_is_not_also_reported_as_an_error() {
        let failed = |error: Value| fold_event(&json!({"type":"session.step.failed","data":{"sessionID":"ses_1","error":error}}), "ses_1", &mut String::new());
        assert!(failed(json!({"type":"aborted","message":"Step interrupted"})).is_empty());
        assert!(matches!(failed(json!({"type":"provider","message":"No credit"})).as_slice(), [HarnessEvent::Notice { level: NoticeLevel::Error, text }] if text == "No credit"));
    }
    #[test]
    fn an_other_tool_cannot_become_a_delegation_through_its_display_name() {
        let mut streamed = String::new();
        let event = json!({
            "type":"session.tool.success",
            "data":{"sessionID":"ses_parent","id":"call_2","name":"session/read","_openCodeName":"read","input":{},
                "content":[{"type":"text","text":"file body"}],"metadata":{"sessionID":"ses_child","truncated":false}}
        });
        let folded = fold_event(&event, "ses_parent", &mut streamed);
        let [HarnessEvent::ToolEnd {details, ..}] = folded.as_slice() else { panic!("one completed tool end"); };
        assert_eq!(details, &Some(json!({"sessionID":"ses_child","truncated":false})));
    }
    /// The labelled agent the connection recorded wins over the result's input (which the result
    /// event may not repeat), so the run row keeps its agent.
    #[test]
    fn a_relabelled_delegation_keeps_the_recorded_agent() {
        let mut streamed = String::new();
        let event = json!({
            "type":"session.tool.success",
            "data":{"sessionID":"ses_parent","id":"call_3","name":"subagent","_openCodeName":"subagent","_openCodeAgent":"explorer","input":{},
                "content":[{"type":"text","text":"Found it"}],"metadata":{"sessionID":"ses_child"}}
        });
        let folded = fold_event(&event, "ses_parent", &mut streamed);
        let [HarnessEvent::ToolEnd { details: Some(details),.. }] = folded.as_slice() else { panic!("one completed tool end"); };
        assert_eq!(details["results"][0]["agent"], "explorer");
    }
    /// A render call's marker line becomes the page card and leaves the output.
    #[test]
    fn a_render_result_publishes_its_page() {
        let mut streamed = String::new();
        let event = json!({
            "type":"session.tool.success",
            "data":{"sessionID":"ses_a","id":"call_4","name":"awui-r-0123456789abcdef_render_html","_openCodeName":"awui-r-0123456789abcdef_render_html","input":{},
                "content":[{"type":"text","text":"Rendered \"Probe\"\nawui-html-render: {\"id\":\"0123456789abcdef0123456789abcdef\",\"title\":\"Probe\",\"height\":240}"}]}
        });
        let folded = fold_event(&event, "ses_a", &mut streamed);
        let [HarnessEvent::ToolEnd { output, details: Some(details),.. }] = folded.as_slice() else { panic!("the tool end"); };
        assert_eq!(output, "Rendered \"Probe\"");
        assert_eq!(details["htmlRender"]["height"], 240);
    }
    /// Only the chat's own session's events fold; another session's are dropped.
    #[test]
    fn an_other_sessions_event_is_dropped() {
        let mut streamed = String::new();
        let event = json!({"type":"session.execution.succeeded","data":{"sessionID":"ses_other"}});
        assert!(fold_event(&event,"ses_a",&mut streamed).is_empty());
        assert!(matches!(fold_event(&json!({"type":"session.execution.succeeded","data":{"sessionID":"ses_a"}}),"ses_a",&mut streamed).as_slice(),[HarnessEvent::Settled]));
    }
}

/// Session IDs only: metadata.sessionId exists in older API responses.
pub fn child(metadata: Option<&Value>) -> Option<String> {
    metadata.and_then(|metadata| metadata.get("sessionID").or_else(|| metadata.get("sessionId"))).and_then(Value::as_str)
        .filter(|id| id.starts_with("ses_") && id.chars().skip(4).all(|ch| ch.is_ascii_alphanumeric())).map(str::to_string)
}

/// A permission card maps to OpenCode's once/always/reject decision at answer time.
pub fn permission(data: &Value, now: i64) -> crate::types::InteractionRequest {
    let id = data.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let action = data.get("action").and_then(Value::as_str).unwrap_or("this");
    let resources: Vec<String> = data.get("resources").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let saves: Vec<String> = data.get("save").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
    let message = [data.get("message").and_then(Value::as_str).unwrap_or("").to_string(), resources.join("\\n")].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\\n");
    let always = if saves.is_empty() { "Always allow".to_string() } else { format!("Always allow ({})", saves.join(", ")) };
    crate::types::InteractionRequest { id, kind: "select".to_string(), title: format!("Allow {action}?"), message: (!message.is_empty()).then_some(message), options: Some(vec!["Allow once".to_string(), always, "Deny".to_string()]), option_details: None, secret: None, created_at: now }
}

pub fn permission_reply(answer: &Value) -> &'static str {
    let value = if answer.get("kind").and_then(Value::as_str) == Some("confirm") && answer.get("confirmed").and_then(Value::as_bool) == Some(true) {
        Some("once".to_string())
    } else { answer.get("value").and_then(Value::as_str).map(str::to_string) };
    match value.as_deref() {
        Some("Allow once") => "once",
        Some(value) if value.starts_with("Always allow") => "always",
        _ => "reject",
    }
}

/// Both form containers read alike on the card and answer paths.
pub(crate) fn fields(form: &Value) -> Vec<Value> {
    form.get("fields").and_then(Value::as_array).cloned().or_else(|| form.get("fields").and_then(Value::as_object).and_then(|fields| fields.get("fields")).and_then(Value::as_array).cloned()).unwrap_or_default()
}

/// A card's answer as the form field's value: the option's value for its label,
/// a number, or the one-element list a single multiselect answer represents.
pub(crate) fn form_value(field: &Value, answer: &Value) -> Option<Value> {
    if field.get("type").and_then(Value::as_str) == Some("boolean") {
        return Some(Value::Bool(answer.get("kind").and_then(Value::as_str) == Some("confirm") && answer.get("confirmed").and_then(Value::as_bool) == Some(true)));
    }
    let selected = answer.get("value").and_then(Value::as_str).unwrap_or("");
    let value = field.get("options").and_then(Value::as_array).into_iter().flatten()
        .find(|option| option.get("label").or_else(|| option.get("value")).and_then(Value::as_str) == Some(selected))
        .map(|option| option.get("value").or_else(|| option.get("label")).and_then(Value::as_str).unwrap_or("").to_string())
        .unwrap_or_else(|| selected.to_string());
    match field.get("type").and_then(Value::as_str) {
        Some("multiselect") => Some(json!([value])),
        Some("integer" | "number") => value.parse::<f64>().ok().filter(|value| value.is_finite()).map(|number| serde_json::Number::from_f64(number).map_or(Value::Null,Value::Number)),
        _ => Some(Value::String(value)),
    }
}

/// A form's first field whose option labels are answers; additional fields use
/// distinct `form:id:field` request IDs, as the queue needs them.
pub fn form_questions(form: &Value, now: i64) -> Vec<(crate::types::InteractionRequest, String)> {
    let form_ref = form.get("form").unwrap_or(form);
    let id = form_ref.get("id").and_then(Value::as_str).unwrap_or("");
    fields(form_ref).iter().enumerate().filter_map(|(index, field)| {
        if !field.is_object() { return None }
        let key = field.get("key").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("q{index}"));
        let title = field.get("title").and_then(Value::as_str).filter(|title| !title.is_empty()).or_else(|| form_ref.get("title").and_then(Value::as_str)).unwrap_or("OpenCode asks").to_string();
        let message = field.get("description").and_then(Value::as_str).map(str::to_string).filter(|text| !text.is_empty());
        let options: Vec<Value> = field.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
        let kind = if field.get("type").and_then(Value::as_str) == Some("boolean") { "confirm" } else if options.is_empty() { "input" } else { "select" };
        let request = crate::types::InteractionRequest { id: format!("{id}:{key}"), kind: kind.to_string(), title, message, options: (!options.is_empty()).then(|| options.iter().filter(|option| option.is_object()).map(|option| option.get("label").or_else(|| option.get("value")).and_then(Value::as_str).unwrap_or("").to_string()).collect()), option_details: (!options.is_empty()).then(|| options.iter().filter(|option| option.is_object()).map(|opt| opt.get("description").and_then(Value::as_str).unwrap_or("").to_string()).collect()), secret: None, created_at: now };
        Some((request, key))
    }).collect()
}

/// The raw todos a todowrite call carried.
pub fn todos_of(raw: &Value) -> Vec<TodoItem> {
    raw.as_array().into_iter().flatten().filter_map(|todo| {
        let text = todo.get("content").or_else(|| todo.get("text")).or_else(|| todo.get("title")).and_then(Value::as_str).unwrap_or("");
        (!text.is_empty()).then(|| TodoItem { text: text.to_string(), status: todo.get("status").and_then(Value::as_str).unwrap_or("pending").to_string(), phase: None })
    }).collect()
}

#[cfg(test)]
mod form_tests {
    use super::*;

    #[test]
    fn fields_keep_their_types_and_container_shapes() {
        let form = json!({"id":"frm_1","title":"Questions","fields":[
            {"key":"pick","title":"Pick","type":"multiselect","options":[{"value":"a","label":"Alpha"}]},
            {"key":"ok","title":"OK?","type":"boolean"},
            {"key":"n","title":"How many","type":"integer"},
            {"key":"why","type":"string"}
        ]});
        let questions = form_questions(&form,1);
        assert_eq!(questions.iter().map(|(request,key)| (request.kind.as_str(),key.as_str())).collect::<Vec<_>>(),[("select","pick"),("confirm","ok"),("input","n"),("input","why")]);
        assert_eq!(questions[3].0.title,"Questions");
        assert_eq!(form_value(&form["fields"][0],&json!({"kind":"select","value":"Alpha"})),Some(json!(["a"])));
        assert_eq!(form_value(&form["fields"][1],&json!({"kind":"confirm","confirmed":true})),Some(json!(true)));
        assert_eq!(form_value(&form["fields"][2],&json!({"kind":"input","value":"3"})),Some(json!(3.0)));
        assert_eq!(form_value(&form["fields"][3],&json!({"kind":"input","value":"because"})),Some(json!("because")));
        assert_eq!(form_value(&form["fields"][2],&json!({"kind":"input","value":"NaN"})),None);
        assert_eq!(form_value(&form["fields"][2],&json!({"kind":"input","value":"1e309"})),None);
        let grouped = json!({"id":"frm_2","fields":{"fields":[{"key":"choice","type":"integer"}]}});
        let fields = fields(&grouped);
        assert_eq!(form_value(&fields[0],&json!({"kind":"input","value":"3"})),Some(json!(3.0)));
        let grouped = json!({"id":"frm_2","fields":{"fields":[{"key":"choice","type":"string"}]}});
        assert_eq!(form_questions(&grouped,1)[0].0.id,"frm_2:choice");
    }
}
