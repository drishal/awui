//! Pi-family stream normalization. `pi.ts` and `omp.ts` share the same frames except for
//! the settled name and protocol metadata; this module keeps those differences in adapter-owned
//! state rather than leaking raw wire records into the chat reducer. `eval` (omp) maps its
//! recorded tool invocations into the same ScriptInfo that Pi's codemode records arrive in,
//! while each call keeps its own code and own reported result instead of a JSON summary.
use std::collections::{HashMap, HashSet};
use serde_json::{Value, json};
use crate::types::{DeltaField, HarnessEvent, InlineImage, InteractionRequest, NoticeLevel, StepUsage};

#[derive(Default)]
pub struct PiFold {
    pub session: String,
    pub title: Option<String>,
    pub state: Option<Value>,
    pub models: Option<Vec<Value>>,
    pub levels: Option<Vec<String>>,
    pub queue: (Vec<String>, Vec<String>),
    /// Pi removes a queued steer just before its user message starts.
    steering_echo: Option<String>,
    pub forms: HashMap<String, String>,
    pub pending: HashSet<String>,
    /// Extension widgets have a bounded high water mark, just as every other harness payload.
    pub extension_values: HashSet<String>,
    /// Inline bytes already belong to a call; ui responses remove them before their result settles.
    pub command_outputs: Vec<String>,
    // Events for a command's own non-model reply are folded at the prompt's call site.
    pub closed: bool,
    /// An initial empty config is not a useful state: wait for get_state/model answers.
    pub models_pending: bool,
    /// The saved session's model omp could not find, said just before it exits instead of opening.
    pub refused_model: Option<String>,
    /// The model omp runs on that the session's current branch does not name: after an open whose saved model was gone,
    /// and after a rewind, which leaves the model change on the branch it left. omp reads a branch's model back only
    /// from its `model_change` entries, so the next prompt writes one; else the next open goes back to the old model.
    pub unrecorded_model: Option<String>,
    /// One agent run is over; a duplicate terminal frame does not end any next run.
    pub settled: bool,
    /// The custom todo entry is projection-only in Pi: it must not create a transcript message.
    pub todos: Option<Vec<crate::types::TodoItem>>,
    /// Pi 1.10 omits an inner call's arguments on its end. Its start already supplied them;
    /// use that exact id so a generic `{}` cannot replace the recorded pathname.
    nested_starts: HashMap<String,(String,Value)>,
}

impl PiFold {
    pub fn config(&self) -> Value {
        let model_key = self.state.as_ref().and_then(crate::session_files::model_key);
        json!({"model":model_key,"thinkingLevel":self.state.as_ref().and_then(|state| state.get("thinkingLevel").and_then(Value::as_str)),"models":self.models.clone().unwrap_or_default(),"thinkingLevels":self.levels.clone().unwrap_or_default()})
    }

    pub fn state_event(&mut self, state: &Value) -> Vec<HarnessEvent> {
        self.state = Some(state.clone());
        self.models_pending = false;
        let mut out = Vec::new();
        if let Some(id) = state.get("sessionId").and_then(Value::as_str) {
            if self.session != id { self.session = id.to_string(); out.push(HarnessEvent::Session { native_id: id.to_string() }); }
        }
        if let Some(title) = state.get("sessionName").and_then(Value::as_str) { self.title = Some(title.to_string()); }
        // The native `todoPhases` stays in state; `PiChat::todos` flattens it for the protocol.
        if let Some(streaming) = state.get("isStreaming").and_then(Value::as_bool) && streaming { out.push(HarnessEvent::Busy); }
        if !self.models_pending { out.push(HarnessEvent::Config { config:self.config() }); }
        out
    }

    pub fn record(&mut self, event: &Value, omp: bool) -> Vec<HarnessEvent> {
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        let ends_run = kind == "session_settled" || (kind == "prompt_result" && omp && event.get("sessionSettled").and_then(Value::as_bool) == Some(true));
        if ends_run {
            if self.settled { return Vec::new() }
            self.settled = true;
        } else if kind == "agent_start" || (omp && kind == "extension_ui_request" && event.get("method").and_then(Value::as_str).is_some_and(|method| matches!(method,"select"|"confirm"|"input"|"editor"|"form"))) {
            self.settled = false;
        }
        match kind {
            "awui_prompt_error" => vec![HarnessEvent::Rejected { message:event.get("message").and_then(Value::as_str).unwrap_or("prompt failed").to_string() },HarnessEvent::Notice { level:NoticeLevel::Error,text:event.get("message").and_then(Value::as_str).unwrap_or("prompt failed").to_string() }],
            "awui_busy" => vec![HarnessEvent::Busy],
            "session_settled" if omp => vec![HarnessEvent::Settled],
            "agent_settled" if !omp => {
                if event.get("aborted").and_then(Value::as_bool) == Some(true) {
                    vec![HarnessEvent::Notice { level: NoticeLevel::Warning, text: "Stopped".to_string() }, HarnessEvent::Settled]
                } else { vec![HarnessEvent::Settled] }
            }
            "prompt_result" if omp => {
                let mut out = Vec::new();
                if event.get("status").and_then(Value::as_str) == Some("error") {
                    out.push(HarnessEvent::Notice { level: NoticeLevel::Error, text: event.get("error").and_then(|error| error.get("message").or(Some(error))).and_then(Value::as_str).unwrap_or("omp prompt failed").to_string() });
                }
                if event.get("sessionSettled").and_then(Value::as_bool) == Some(true) { out.push(HarnessEvent::Settled); }
                out
            }
            "agent_start" => {
                self.steering_echo = None;
                vec![HarnessEvent::Busy]
            }
            "session_info_changed" if omp => {
                if let Some(name) = event.get("name").and_then(Value::as_str) {
                    self.title = Some(name.to_string());
                    vec![HarnessEvent::Title { title: name.to_string() }]
                } else { Vec::new() }
            }
            "thinking_level_changed" => event.get("level").and_then(Value::as_str).map(|level| vec![HarnessEvent::Config { config: json!({"thinkingLevel":level}) }]).unwrap_or_default(),
            "message_start" => {
                let Some(message) = event.get("message") else { return Vec::new() };
                match message.get("role").and_then(Value::as_str).unwrap_or("") {
                    "assistant" => vec![HarnessEvent::AssistantStart { model: message.get("model").and_then(Value::as_str).map(str::to_string) }],
                    "user" => {
                        let count = message.get("content").and_then(Value::as_array).map_or(0, |blocks| blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("image")).count()) as u32;
                        // Every image block is turned into an id. Valid base64 is stored; an opaque reference stays opaque.
                        let images = user_image_refs(message.get("content"));
                        let text = text_of(message.get("content"));
                        let interjected = self.steering_echo.take().as_deref() == Some(text.as_str());
                        vec![HarnessEvent::UserMessage { text, image_count: Some(count), images, source: None, interjected }]
                    }
                    "custom" => {
                        let kind = message.get("customType").and_then(Value::as_str);
                        let (content, details) = (text_of(message.get("content")), message.get("details"));
                        let mut out = Vec::new();
                        let reports = crate::subagents::message_reports(kind, &content, details);
                        if !reports.is_empty() { out.push(HarnessEvent::SubagentReports { reports }); }
                        let jobs = crate::jobs::job_reports(kind, &content, details);
                        if !jobs.is_empty() { out.push(HarnessEvent::JobReports { jobs: jobs.iter().map(crate::jobs::BackgroundJob::to_json).collect() }); }
                        // An extension also uses messages to speak to the model alone; those are not the person's to read.
                        let notice = (message.get("display").and_then(Value::as_bool) == Some(true)).then(|| crate::history::extension_message(kind,message.get("content"))).flatten();
                        if let Some((title,text,detail,markdown)) = notice { out.push(HarnessEvent::ExtensionMessage { level:NoticeLevel::Info,title,text,detail,markdown }); }
                        out
                    }
                    _ => Vec::new(),
                }
            }
            "message_update" => {
                let Some(inner) = event.get("assistantMessageEvent") else { return Vec::new() };
                let field = match inner.get("type").and_then(Value::as_str) {
                    Some("text_delta") => DeltaField::Text,
                    Some("thinking_delta") => DeltaField::Thinking,
                    _ => return Vec::new(),
                };
                inner.get("delta").and_then(Value::as_str).filter(|delta| !delta.is_empty()).map(|delta| vec![HarnessEvent::AssistantDelta { field,delta:delta.to_string() }]).unwrap_or_default()
            }
            "message_end" => {
                let Some(message) = event.get("message") else { return Vec::new() };
                if message.get("role").and_then(Value::as_str) == Some("custom") {
                    if message.get("customType").and_then(Value::as_str) == Some("rpiv-todo-state") {
                        self.todos = Some(crate::todos::normalize(message.get("data").unwrap_or(&Value::Null)));
                    }
                    return Vec::new();
                }
                if message.get("role").and_then(Value::as_str) != Some("assistant") { return Vec::new() }
                let (text, thinking) = assistant_parts(message);
                let error = match message.get("stopReason").and_then(Value::as_str) {
                    Some("error") => Some(message.get("errorMessage").and_then(Value::as_str).filter(|text| !text.is_empty()).unwrap_or("Request failed").to_string()),
                    Some("aborted") => Some("Stopped".to_string()),
                    _ => None,
                };
                vec![HarnessEvent::AssistantEnd { text, thinking, error, usage: step_usage(message.get("usage")) }]
            }
            "tool_execution_start" => {
                let id = event.get("toolCallId").and_then(Value::as_str).unwrap_or("tool").to_string();
                let name = event.get("toolName").and_then(Value::as_str).unwrap_or("tool").to_string();
                let args = event.get("args").cloned().unwrap_or_else(|| json!({}));
                if let Some(parent) = nested_parent(event) {
                    // A running script's children are known to have ends; still cap a broken
                    // harness's unclosed claims as every other recorded payload is capped.
                    if self.nested_starts.len() < 256 { self.nested_starts.insert(id.clone(),(name.clone(),args.clone())); }
                    // An inner event is part of the parent's record, never a row of its own.
                    let details = json!({"nestedCalls":{"calls":[{"name":name,"arguments":args,"id":id,"status":"running"}]}});
                    return vec![HarnessEvent::ToolUpdate { tool_call_id: parent.to_string(), output: String::new(), details: Some(details) }];
                }
                vec![HarnessEvent::ToolStart { tool_call_id: id, name, args }]
            }
            "tool_execution_update" => {
                let Some(id) = event.get("toolCallId").and_then(Value::as_str) else { return Vec::new() };
                let result = event.get("partialResult").cloned().unwrap_or(Value::Null);
                let mut output = result_text(&result);
                let details = result.get("details").cloned();
                if let Some(parent) = nested_parent(event) {
                    // A partial inner result is real progress, not an outer-call delta. Keep it
                    // beside the same nested id so the reducer can merge it with start and end.
                    let mut nested = details.unwrap_or_else(|| json!({}));
                    nested["nestedCalls"] = json!({"calls":[{"id":id,"name":event.get("toolName").and_then(Value::as_str).unwrap_or("tool"),"arguments":event.get("args").cloned().unwrap_or(json!({})),"status":"running","output":output}]});
                    return vec![HarnessEvent::ToolUpdate { tool_call_id: parent.to_string(), output: String::new(), details: Some(nested) }];
                }
                if matches!(event.get("toolName").and_then(Value::as_str),Some("codemode"|"eval")) { output = script_output(output); }
                vec![HarnessEvent::ToolOutput { tool_call_id: id.to_string(), output, details }]
            }
            "tool_execution_end" => {
                let id = event.get("toolCallId").and_then(Value::as_str).unwrap_or("tool").to_string();
                let result = event.get("result").cloned().unwrap_or(Value::Null);
                let name = event.get("toolName").and_then(Value::as_str).unwrap_or("tool");
                let mut output = result_text(&result);
                if name == "codemode" || name == "eval" { output = script_output(output); }
                let is_error = event.get("isError").and_then(Value::as_bool) == Some(true);
                let mut details = result.get("details").cloned();
                if let Some(parent) = nested_parent(event) {
                    let args = self.nested_starts.remove(&id).filter(|(started,_)| *started == name).map(|(_,args)| args).or_else(|| event.get("args").cloned()).unwrap_or(json!({}));
                    let mut row = json!({"name":name,"arguments":args,"id":id,"status":if is_error { "error" } else { "done" },"output":output});
                    if let Some(duration) = event.get("durationMs").cloned() { row["durationMs"] = duration; }
                    if is_error { row["error"] = json!(output.chars().take(500).collect::<String>()); }
                    if let Some(details) = details { row["details"] = details; }
                    return vec![HarnessEvent::ToolUpdate { tool_call_id: parent.to_string(), output: String::new(), details: Some(json!({"nestedCalls":{"calls":[row]}})) }];
                }
                if let Some(render) = crate::render_token::html_render_from_details(name, event.get("args").unwrap_or(&Value::Null), details.as_ref().unwrap_or(&Value::Null)) {
                    let reference = render.clone();
                    if let Some(details) = details.as_mut() { details["htmlRender"] = reference; }
                }
                // Native Pi persists nested calls beside the result rather than under details.
                // Present both records to the same reducer without duplicating a partial table.
                if (name == "codemode" || name == "eval") && result.get("nestedCalls").is_some() {
                    let mut facts = details.unwrap_or_else(|| json!({}));
                    facts["nestedCalls"] = result.get("nestedCalls").cloned().unwrap_or(Value::Null);
                    details = Some(facts);
                }
                let images = inline_images(result.get("content"));
                let mut out = vec![HarnessEvent::ToolEnd { tool_call_id: id.clone(), output, is_error, details }];
                if !images.is_empty() { out.push(HarnessEvent::ToolImages { tool_call_id: id, images }); }
                out
            }
            "queue_update" => {
                let steering = strings(event.get("steering"));
                let follow_up = strings(event.get("followUp"));
                self.steering_echo = match self.queue.0.split_first() {
                    Some((first, rest)) if rest == steering => Some(first.clone()),
                    _ => None,
                };
                self.queue = (steering.clone(), follow_up.clone());
                vec![HarnessEvent::Queue { steering, follow_up }]
            }
            "compaction_start" => vec![HarnessEvent::Compacting { active: true }],
            "compaction_end" => {
                let mut out = vec![HarnessEvent::Compacting { active: false }];
                let text = if let Some(error) = event.get("errorMessage").and_then(Value::as_str).filter(|text| !text.is_empty()) { format!("Compaction failed: {error}") }
                    else if event.get("aborted").and_then(Value::as_bool) == Some(true) { "Compaction cancelled".to_string() }
                    else if event.get("reason").and_then(Value::as_str) == Some("manual") { "Compacted conversation".to_string() }
                    else { "Compacted conversation automatically".to_string() };
                out.push(HarnessEvent::Notice { level: if text.starts_with("Compaction failed") { NoticeLevel::Error } else if text == "Compaction cancelled" { NoticeLevel::Warning } else { NoticeLevel::Info }, text });
                out
            }
            "auto_retry_start" => {
                let delay = event.get("delayMs").and_then(Value::as_f64).unwrap_or(0.0).round() as i64 / 1000;
                vec![HarnessEvent::Notice { level: NoticeLevel::Warning, text: format!("Retrying (attempt {} / {}) in {delay}s: {}", event.get("attempt").unwrap_or(&Value::Null), event.get("maxAttempts").unwrap_or(&Value::Null), event.get("errorMessage").and_then(Value::as_str).unwrap_or("error")) }]
            }
            "auto_retry_end" if event.get("success").and_then(Value::as_bool) == Some(false) => vec![HarnessEvent::Notice { level: NoticeLevel::Error, text: format!("Retries exhausted: {}", event.get("finalError").and_then(Value::as_str).unwrap_or("error")) }],
            "retry_fallback_applied" => {
                let from = event.get("from").and_then(Value::as_str).unwrap_or("");
                let to = event.get("to").and_then(Value::as_str).unwrap_or("another model");
                let reason = event.get("reason").and_then(Value::as_str).unwrap_or("");
                vec![HarnessEvent::Notice { level: NoticeLevel::Warning, text: format!("Switched {}{to}{}", if from.is_empty() { String::new() } else { format!("{from} to ") }, if reason.is_empty() { String::new() } else { format!(": {reason}") }) }]
            }
            "extension_error" => vec![HarnessEvent::Notice { level: NoticeLevel::Error, text: format!("Extension error: {}", event.get("error").and_then(Value::as_str).unwrap_or("unknown")) }],
            "extension_ui_request" => self.extension_ui(event),
            _ => Vec::new(),
        }
    }

    fn extension_ui(&mut self, event: &Value) -> Vec<HarnessEvent> {
        let Some(id) = event.get("id").and_then(Value::as_str) else { return Vec::new() };
        match event.get("method").and_then(Value::as_str).unwrap_or("") {
            "select" | "confirm" | "input" | "editor" | "form" => {
                let method = event.get("method").and_then(Value::as_str).unwrap_or("select");
                if method == "form" {
                    let html = event.get("html").and_then(Value::as_str).unwrap_or("");
                    if html.trim().is_empty() || html.len() > 1_000_000 {
                        return vec![HarnessEvent::Notice { level: NoticeLevel::Error, text: if html.is_empty() { "omp asked an empty form question.".to_string() } else { "omp's form question is too large to show here.".to_string() } }];
                    }
                    self.forms.insert(id.to_string(), html.to_string());
                }
                self.pending.insert(id.to_string());
                let secret = method == "input" && (event.get("secret").and_then(Value::as_bool) == Some(true) || ["title", "message", "placeholder"].iter().filter_map(|key| event.get(*key).and_then(Value::as_str)).collect::<Vec<_>>().join(" ").to_ascii_lowercase().split(|ch:char| !ch.is_ascii_alphabetic()).any(|word| matches!(word,"password"|"passphrase"|"passcode"|"secret")));
                vec![HarnessEvent::Request(InteractionRequest {
                    id: id.to_string(), kind: method.to_string(), title: if method == "form" { "Answer the form".to_string() } else { event.get("title").and_then(Value::as_str).unwrap_or("").to_string() },
                    message: event.get("message").and_then(Value::as_str).map(str::to_string), options: event.get("options").and_then(Value::as_array).map(|options| options.iter().filter_map(Value::as_str).map(str::to_string).collect()),
                    option_details: None, secret: secret.then_some(true), created_at: crate::chats::now_ms(),
                })]
            }
            "cancel" => {
                let target = event.get("targetId").and_then(Value::as_str).unwrap_or("");
                self.pending.remove(target);
                self.forms.remove(target);
                if target.is_empty() { Vec::new() } else { vec![HarnessEvent::RequestCancelled { request_id: target.to_string(), outcome: "Cancelled".into() }] }
            }
            "notify" => vec![HarnessEvent::Notice { level: match event.get("notifyType").and_then(Value::as_str) { Some("error") => NoticeLevel::Error, Some("warning") => NoticeLevel::Warning, _ => NoticeLevel::Info }, text: event.get("message").and_then(Value::as_str).unwrap_or("").to_string() }],
            "setStatus" => vec![HarnessEvent::ExtensionStatus { key: event.get("statusKey").and_then(Value::as_str).unwrap_or("status").to_string(), text: event.get("statusText").and_then(Value::as_str).map(str::to_string) }],
            "setWidget" => vec![HarnessEvent::ExtensionStatus { key: format!("widget:{}",event.get("widgetKey").and_then(Value::as_str).unwrap_or("widget")), text: event.get("widgetLines").and_then(Value::as_array).map(|lines| lines.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")) }],
            "open_url" => vec![HarnessEvent::Notice { level: NoticeLevel::Info, text: format!("omp asks to open {}",event.get("url").and_then(Value::as_str).unwrap_or("a URL")) }],
            _ => Vec::new(),
        }
    }
}

fn nested_parent(event: &Value) -> Option<&str> { event.get("parentToolCallId").and_then(Value::as_str).filter(|id| !id.is_empty()).and_then(|id| id.split('/').next()) }

pub fn text_of(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("text")).filter_map(|block| block.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

pub fn result_text(result: &Value) -> String {
    if let Some(text) = result.as_str() { return text.to_string() }
    if let Some(content) = result.get("content") {
        let text = text_of(Some(content));
        if !text.is_empty() { return text }
        let count = content.as_array().map_or(0, |blocks| blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("image")).count());
        if count > 0 { return format!("[{count} image{}]", if count == 1 { "" } else { "s" }); }
        return String::new();
    }
    if result.is_null() { String::new() } else { serde_json::to_string_pretty(result).unwrap_or_default() }
}

pub fn assistant_parts(message: &Value) -> (String, String) {
    let blocks = message.get("content").and_then(Value::as_array).into_iter().flatten();
    let mut text = Vec::new();
    let mut thinking = Vec::new();
    for block in blocks {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => { if let Some(part) = block.get("text").and_then(Value::as_str) { text.push(part); } }
            Some("thinking") if block.get("redacted").and_then(Value::as_bool) != Some(true) => { if let Some(part) = block.get("thinking").and_then(Value::as_str) { thinking.push(part); } }
            _ => {}
        }
    }
    (text.join("\n"), thinking.join("\n"))
}

fn step_usage(usage: Option<&Value>) -> Option<StepUsage> {
    let usage = usage?;
    let value = StepUsage { input: number(usage.get("input")), output: number(usage.get("output")), cache_read: number(usage.get("cacheRead")), cache_write: number(usage.get("cacheWrite")), cost: usage.get("cost").and_then(|cost| cost.get("total")).and_then(Value::as_f64).filter(|cost| *cost != 0.0) };
    ((value.input + value.output + value.cache_read + value.cache_write) > 0).then_some(value)
}
pub fn number(value: Option<&Value>) -> u64 { value.and_then(Value::as_u64).unwrap_or(0) }
fn strings(value: Option<&Value>) -> Vec<String> { value.and_then(Value::as_array).map(|rows| rows.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default() }
/// Prompt images are references, never inline bytes on a chat snapshot. Native inline attachments
/// use the store's 32-hex id. A non-decodable block keeps its opaque reference, never a fake digest.
fn user_image_refs(content: Option<&Value>) -> Vec<Value> {
    inline_images(content).into_iter().filter_map(|image|awui_core::image_store::remember_image(&image.mime_type,&image.data).or_else(||(!image.data.is_empty()).then(||json!({"id":image.data,"mimeType":image.mime_type})))).collect()
}

fn inline_images(content: Option<&Value>) -> Vec<InlineImage> {
    content.and_then(Value::as_array).into_iter().flatten().filter(|block| block.get("type").and_then(Value::as_str) == Some("image")).filter_map(|block| Some(InlineImage { mime_type: block.get("mimeType").and_then(Value::as_str).unwrap_or("image/png").to_string(), data: block.get("data").and_then(Value::as_str)?.to_string() })).filter(|image|!image.data.is_empty()).take(8).collect()
}
fn script_output(text: String) -> String { crate::history::script_output(&text) }

pub fn model_info(model: &Value, omp: bool) -> Option<Value> {
    let provider = model.get("provider").and_then(Value::as_str)?;
    let id = model.get("id").and_then(Value::as_str)?;
    let mut info = json!({"key":format!("{provider}/{id}"),"provider":provider,"id":id,"name":model.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or(id)});
    if let Some(reasoning) = model.get("reasoning").and_then(Value::as_bool) { info["reasoning"] = json!(reasoning); }
    if let Some(input) = model.get("input").and_then(Value::as_array) { info["vision"] = json!(input.iter().any(|format| format.as_str() == Some("image"))); }
    let levels = if omp {
        model.get("thinking").and_then(|thinking| thinking.get("efforts")).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>()
    } else {
        let mut supported = Vec::new();
        if model.get("reasoning").and_then(Value::as_bool) == Some(true) {
            for level in ["minimal", "low", "medium", "high", "xhigh", "max"] {
                let mapped = model.get("thinkingLevelMap").and_then(|map| map.get(level));
                if mapped.is_some_and(Value::is_null) { continue }
                if matches!(level,"xhigh"|"max") && mapped.is_none() { continue }
                supported.push(level.to_string());
            }
        }
        supported
    };
    if !levels.is_empty() { info["levels"] = json!(levels); }
    Some(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pi_family_delivers_each_steer_when_it_leaves_the_queue() {
        for omp in [false, true] {
            let mut fold = PiFold::default();
            let echo = json!({"type":"message_start","message":{"role":"user","content":[{"type":"text","text":"same steer"}]}});
            let queued = |steering: &[&str]| json!({"type":"queue_update","steering":steering,"followUp":[]});
            assert_eq!(fold.record(&queued(&["same steer", "same steer"]), omp), vec![
                HarnessEvent::Queue { steering: vec!["same steer".into(), "same steer".into()], follow_up: vec![] },
            ]);
            for remaining in [&["same steer"][..], &[][..]] {
                fold.record(&queued(remaining), omp);
                assert!(matches!(fold.record(&echo, omp).as_slice(), [HarnessEvent::UserMessage { interjected: true, .. }]));
            }
            fold.record(&json!({"type":"agent_start"}), omp);
            assert!(matches!(fold.record(&echo, omp).as_slice(), [HarnessEvent::UserMessage { interjected: false, .. }]));
        }
    }

    #[test]
    fn nested_partial_progress_keeps_its_own_output_and_details() {
        let mut fold = PiFold::default();
        let events = fold.record(&json!({"type":"tool_execution_update","toolCallId":"outer/1","parentToolCallId":"outer","toolName":"bg_task","args":{"action":"spawn","command":"cargo test"},"partialResult":{"content":[{"type":"text","text":"started"}],"details":{"task":{"id":"bg-1","command":"cargo test","status":"running"}}}}),false);
        assert_eq!(events.len(),1);
        let HarnessEvent::ToolUpdate { output, details, .. } = &events[0] else { panic!("nested update") };
        assert!(output.is_empty());
        assert_eq!(details.as_ref().unwrap()["nestedCalls"]["calls"][0]["output"],"started");
        assert_eq!(details.as_ref().unwrap()["nestedCalls"]["calls"][0]["status"],"running");
    }

    #[test]
    fn the_recorded_tool_result_carries_its_details_and_not_a_duplicate_session() {
        let mut fold = PiFold::default();
        let events = fold.record(&json!({"type":"tool_execution_end","toolCallId":"c1","toolName":"bash","result":{"content":[{"type":"text","text":"a.txt"}],"details":{"exit":0}},"isError":false}),false);
        assert_eq!(events.len(),1);
        let HarnessEvent::ToolEnd { output, details, .. } = &events[0] else { panic!("tool end") };
        assert_eq!(output,"a.txt");
        assert_eq!(details.as_ref().unwrap()["exit"],0);
        assert!(fold.record(&json!({"type":"agent_settled","aborted":false}),false).contains(&HarnessEvent::Settled));
        let mut dedup = PiFold::default();
        assert!(dedup.record(&json!({"type":"agent_start"}),true).contains(&HarnessEvent::Busy));
        let prompt_result = json!({"type":"prompt_result","sessionSettled":true});
        assert!(dedup.record(&prompt_result,true).contains(&HarnessEvent::Settled));
        assert!(dedup.record(&json!({"type":"session_settled"}),true).is_empty());
        assert!(dedup.record(&json!({"type":"agent_start"}),true).contains(&HarnessEvent::Busy));
        assert!(dedup.record(&json!({"type":"session_settled"}),true).contains(&HarnessEvent::Settled));
    }

    #[test]
    fn an_omp_model_keeps_per_model_efforts_and_nested_provider_slashes() {
        let model = model_info(&json!({"provider":"fakeomp","id":"org/m2","name":"M2","reasoning":true,"thinking":{"efforts":["low","high","max"]},"baseUrl":"http://secret"}),true).unwrap();
        assert_eq!(model["key"],"fakeomp/org/m2");
        assert_eq!(model["levels"],json!(["low","high","max"]));
        assert!(model.get("baseUrl").is_none());
    }

    #[test]
    fn a_form_stays_server_side_and_a_password_request_is_masked() {
        let mut fold = PiFold::default();
        let form = fold.record(&json!({"type":"extension_ui_request","id":"f","method":"form","html":"<form><input name=\"answer\"></form>"}),true);
        assert_eq!(form.len(),1);
        assert!(fold.forms.get("f").unwrap().contains("answer"));
        let HarnessEvent::Request(request) = &form[0] else { panic!("request") };
        assert_eq!(request.kind,"form");
        let password = fold.record(&json!({"type":"extension_ui_request","id":"p","method":"input","title":"sudo password required"}),true);
        let HarnessEvent::Request(request) = &password[0] else { panic!("request") };
        assert_eq!(request.secret,Some(true));
        let form = fold.record(&json!({"type":"extension_ui_request","id":"f","method":"form","html":"<form><input name=\"answer\"></form>"}),true);
        let HarnessEvent::Request(serialized) = &form[0] else { panic!("request") };
        assert!(!serde_json::to_string(serialized).unwrap().contains("<form>"));
    }
}
