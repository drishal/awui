//! Pi and omp JSON-lines native adapters. They remain the source of truth for authentication,
//! models, extension requests, queue ownership and session files; awui only translates their wire.
//! Pi's `rpc` and omp's `rpc-ui` use one transport, with omp's negotiation and control names kept
//! at this boundary. A read-only launch always puts its allow/deny flags after configured arguments.
//! Existing session JSONL files are never rewritten: fork and handoff create separate private files.

use std::path::{Path, PathBuf};
use std::sync::{Arc,Mutex};
use serde_json::{Value, json};
use crate::pi_rpc::PiRpc;
use crate::types::{Adapter, Capabilities, HarnessEvent, HarnessStatus, LiveChat, NoticeLevel, OpenChat, SessionRow, TodoItem};

pub const PI_READ_ONLY_ARGS: [&str; 4] = ["--no-tools", "--tools", "read,grep,find,ls", "--no-mcp"];
pub const OMP_READ_ONLY_ARGS: [&str; 4] = ["--no-tools", "--tools=read,grep,glob", "--no-extensions", "--approval-mode=always-ask"];
const AWUI_WRITE_TOOLS: &str = "bash,edit,write,powershell";

/// One live native child, with its most recent complete config and extension-form state shared by
/// synchronous reads. method() owns command serialization, so list/models/steer may not interleave
/// in one RPC slot, and the reader owns native event ordering.
pub struct PiChat {
    rpc: Arc<PiRpc>,
    fold: Arc<Mutex<crate::pi_events::PiFold>>,
    omp: bool,
    /// The folder this harness keeps sessions under, to find a subagent's transcript beside its parent's.
    sessions: Option<PathBuf>,
    pub(crate) events: tokio::sync::mpsc::UnboundedSender<HarnessEvent>,
    pub(crate) ready: Arc<(Mutex<bool>,std::sync::Condvar)>,
}

impl PiChat {
    fn method(&self, name: &str, fields: Value) -> Result<Value, String> { self.rpc.call(name, fields) }
    fn cached_state(&self) -> Option<Value> { self.fold.lock().ok().and_then(|fold| fold.state.clone()) }
    /// rpiv-todo survives compaction and codemode by persisting custom session entries,
    /// not transcript results. A present `tasks` array is authoritative even when empty.
    fn persisted_todos(&self) -> Option<Vec<TodoItem>> {
        if let Some(todos) = self.fold.lock().ok().and_then(|fold| fold.todos.clone()) { return Some(todos) }
        let entries = self.method("get_entries",json!({})).ok()?;
        let entries = entries.get("entries").and_then(Value::as_array)?;
        let persisted = crate::todos::pi_entries(entries)?;
        if let Ok(mut fold) = self.fold.lock() { fold.todos = Some(persisted.clone()); }
        Some(persisted)
    }
    /// Asked fresh, never read from the fold: a state read during the last run still says streaming after it settled,
    /// and a prompt queued as a follow-up on that word would wait in an idle Pi for good.
    pub(crate) fn state_is_running(&self) -> bool {
        self.method("get_state",json!({})).ok().and_then(|state| state.get("isStreaming").or_else(|| state.get("streaming")).and_then(Value::as_bool)).unwrap_or(false)
    }
    fn remove_queued(&self) {
        let queue = self.fold.lock().map(|fold| fold.queue.clone()).unwrap_or_default();
        for (queue,messages) in [("steering",queue.0),("followUp",queue.1)] {
            for message in messages { let _ = self.method("remove_queued_message",json!({"message":message,"queue":queue})); }
        }
    }
    fn message(&self, text: String, kind: &str) -> bool { self.method(kind, json!({"message":text})).is_ok() }
    fn usage_of(stats: &Value) -> Option<Value> {
        let tokens = stats.get("tokens")?;
        let n = |key: &str| tokens.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let cost = stats.get("cost").and_then(Value::as_f64).filter(|value| *value > 0.0);
        Some(json!({"turns":stats.get("userMessages").and_then(Value::as_u64).unwrap_or(0),"steps":stats.get("assistantMessages").and_then(Value::as_u64).unwrap_or(0),"input":n("input"),"cachedInput":n("cacheRead"),"cacheWrite":n("cacheWrite"),"output":n("output"),"cost":cost}))
    }
    fn publish_ready(&self) {
        let (lock,wake) = &*self.ready;
        if let Ok(mut ready) = lock.lock() { *ready = true; }
        wake.notify_all();
    }
}

impl LiveChat for PiChat {
    fn can_park(&self, cwd: &Path) -> bool {
        if self.rpc.is_closed() || !self.omp && self.sessions.is_none() { return false; }
        let native = self.native_id();
        if native.is_empty() { return false; }
        // Fresh state: no streaming, compaction, or queued message while the child can still take it.
        let Some(state) = self.method("get_state", json!({})).ok() else { return false };
        if state.get("isStreaming").and_then(Value::as_bool) == Some(true) || state.get("isCompacting").and_then(Value::as_bool) == Some(true) { return false; }
        let folded = self.fold.lock().ok().map(|fold| fold.queue.clone()).unwrap_or_default();
        if !folded.0.is_empty() || !folded.1.is_empty() { return false; }
        if state.get("queueSteering").and_then(Value::as_array).is_some_and(|steering| !steering.is_empty()) { return false; }
        if let Some(queue) = state.get("queue") {
            if queue.get("steering").and_then(Value::as_array).is_some_and(|steering| !steering.is_empty()) { return false; }
            if queue.get("followUp").and_then(Value::as_array).is_some_and(|queue| !queue.is_empty()) { return false; }
        }
        // An actual saved session file in this folder (not only the transcript reader's default).
        // A saved session file in this store whose cwd matches (the referenced pi_sessions check).
        let Some(root) = self.sessions.as_ref() else { return false };
        let Some(file) = crate::pi_sessions::session_file(root, &native) else { return false };
        let cwd_text = cwd.to_string_lossy();
        crate::session_files::read_entries(&file).map(|entries| entries.iter().any(|entry| entry.get("cwd").and_then(Value::as_str).is_none_or(|saved| saved == cwd_text.as_ref() || saved.is_empty()))).unwrap_or(false)
    }
    fn subagent_file(&self, run: &Value) -> Option<PathBuf> {
        let root = self.sessions.as_deref()?;
        let session = crate::pi_sessions::session_file(root, &self.native_id())?;
        if self.omp { crate::subagents::omp_run_file(&session, root, run) } else { crate::subagents::pi_run_file(&session, run) }
    }
    fn native_id(&self) -> String { self.fold.lock().map(|fold| fold.session.clone()).unwrap_or_default() }
    fn prompt(&self, text: String, source: Option<&'static str>) { self.prompt_with_images(text,source,Vec::new()) }
    fn prompt_with_images(&self, text: String, _source: Option<&'static str>, images: Vec<Value>) {
        // Acceptance is synchronous; output and settling stream separately from the child's events.
        // An ordinary prompt that cannot be sent is reported by a synthetic local notice event in
        // the adapter's event channel, without echoing secret input or inventing a successful turn.
        let command = self.omp && text.trim_start().starts_with('/');
        if command && let Ok(mut fold) = self.fold.lock() { fold.command_outputs.clear(); }
        // Here and not at the open: looking at an old chat must not write to its session.
        let unrecorded = if command { None } else { self.fold.lock().ok().and_then(|mut fold| fold.unrecorded_model.take()) };
        if let Some(model) = unrecorded { let _ = self.set_config(&json!({"model":model})); }
        let Ok(fields) = image_fields(text.clone(),&images) else { let _ = self.events.send(HarnessEvent::Rejected { message:"an attached image is missing".into() }); let _ = self.events.send(HarnessEvent::Notice { level:NoticeLevel::Error,text:"an attached image is missing".into() }); return };
        match self.method("prompt",fields) {
            Ok(answer) if self.omp && answer.get("agentInvoked").and_then(Value::as_bool) == Some(false) => {
                let outputs = self.fold.lock().map(|mut outputs| std::mem::take(&mut outputs.command_outputs)).unwrap_or_default().join("\n\n");
                let _ = self.events.send(HarnessEvent::UserMessage { text,image_count:None,images:Vec::new(),source:None,interjected:false });
                let _ = self.events.send(HarnessEvent::AssistantStart { model:None });
                let _ = self.events.send(HarnessEvent::AssistantEnd { text:format!("```text\n{}\n```",if outputs.trim().is_empty() { "(no output)" } else { &outputs }),thinking:String::new(),error:None,usage:None });
                let _ = self.events.send(HarnessEvent::Settled);
            }
            // An extension's command ran right there: no agent run follows to end the turn.
            Ok(answer) if answer.get("disposition").and_then(Value::as_str) == Some("handled") => { let _ = self.events.send(HarnessEvent::Settled); }
            Ok(_) => {}
            Err(error) if error.to_ascii_lowercase().contains("already processing") => { let _ = self.events.send(HarnessEvent::Busy); },
            Err(error) => { let _ = self.events.send(HarnessEvent::Rejected { message:error.clone() }); let _ = self.events.send(HarnessEvent::Notice { level:NoticeLevel::Error,text:error }); },
        }
    }
    fn stop(&self) {
        if self.omp { self.remove_queued(); } else { let _ = self.method("clear_queue",json!({})); }
        let _ = self.method("abort",json!({}));
        if !self.omp { return }
        // omp's abort ends the run and leaves its background agents working: a stop is for them too.
        let agents = self.method("get_subagents",json!({})).unwrap_or_default();
        for agent in agents["subagents"].as_array().into_iter().flatten().filter(|agent| agent["status"] == "running") {
            let _ = self.method("cancel_subagent",json!({"subagentId":agent["id"]}));
        }
    }
    fn dispose(&self) {
        // Disposal wakes every outstanding command before the child is killed; none is allowed
        // to remain blocked on the response a dead process cannot write.
        let (answer_lock, wake) = &*self.rpc.answers;
        if let Ok(mut answers) = answer_lock.lock() { answers.closed = true; }
        wake.notify_all();
        self.rpc.kill();
    }
    fn steer(&self, text: String) -> bool { self.steer_with_images(text, Vec::new()) }
    fn follow_up(&self, text: String) -> bool { self.message(text,"follow_up") }
    fn steer_with_images(&self, text: String, images: Vec<Value>) -> bool {
        let Ok(mut fields) = image_fields(text.clone(), &images) else { return false };
        if self.omp {
            return self.method("steer", fields).is_ok();
        }
        if let Some(command) = text.strip_prefix('/') {
            // Pi's steer rejects extension commands. Prompt would execute them immediately.
            let name = command.split(' ').next().unwrap_or_default();
            let commands = self.method("get_commands", json!({})).ok();
            let use_steer = commands.as_ref().and_then(|data| data["commands"].as_array()).is_none_or(|commands| {
                commands.iter().any(|command| command["name"] == name && command["source"].as_str().unwrap_or("extension") == "extension")
            });
            if use_steer {
                return self.method("steer", fields).is_ok();
            }
        }
        // Let Pi choose between steering the current turn and starting the next one.
        fields["streamingBehavior"] = json!("steer");
        self.method("prompt", fields).is_ok()
    }
    fn follow_up_with_images(&self, text: String, images: Vec<Value>) -> bool { image_fields(text,&images).ok().is_some_and(|fields|self.method("follow_up",fields).is_ok()) }
    fn replace_queue(&self, steering: &[String], follow_up: &[String]) -> bool {
        if self.omp { self.remove_queued(); } else if self.method("clear_queue",json!({})).is_err() { return false }
        for text in steering { if !self.message(text.clone(),"steer") { return false } }
        for text in follow_up { if !self.message(text.clone(),"follow_up") { return false } }
        true
    }
    fn compact(&self, instructions: Option<&str>) -> bool {
        let fields = instructions.map(|text| json!({"customInstructions":text})).unwrap_or_else(||json!({}));
        self.method("compact",fields).is_ok()
    }
    fn set_config(&self, patch: &Value) -> bool {
        if let Some(model) = patch.get("model").and_then(Value::as_str) {
            let Some(slash) = model.find('/').filter(|slash| *slash > 0) else { return false };
            if self.method("set_model",json!({"provider":&model[..slash],"modelId":&model[slash + 1..]})).is_err() { return false }
            // Levels are the model's own: the last model's would be offered for this one.
            let levels = self.read_levels();
            if let Ok(mut fold) = self.fold.lock() { fold.unrecorded_model = None; if levels.is_some() { fold.levels = levels; } }
        }
        if let Some(level) = patch.get("thinkingLevel").and_then(Value::as_str) {
            if self.method("set_thinking_level",json!({"level":level})).is_err() { return false }
        }
        if let Ok(state) = self.method("get_state",json!({}))
            && let Ok(mut fold) = self.fold.lock()
        { let _ = fold.state_event(&state); }
        true
    }
    fn rename(&self, name: &str) -> bool { self.method("set_session_name",json!({"name":name})).is_ok() }
    fn pin_account(&self, index: u32) -> Result<(), String> {
        self.method("prompt",json!({"message":format!("/session pin {index}")})).map(|_| ())
    }
    fn config(&self) -> Option<Value> {
        Some(self.fold.lock().ok()?.config())
    }
    fn models(&self) -> Option<Value> { self.fold.lock().ok()?.models.clone().map(|models| json!(models)) }
    fn refresh_models(&self) -> bool {
        // Neither has a refresh command: the list is asked for again, and the one already shown stays until the
        // answer is in. Emptying it first drew the chat with "No model" and nothing to pick.
        let Some(models) = self.read_models().ok().filter(|models| !models.is_empty()) else { return false };
        let levels = self.read_levels();
        if let Ok(mut fold) = self.fold.lock() {
            fold.models = Some(models);
            if levels.is_some() { fold.levels = levels; }
        }
        true
    }
    fn usage(&self) -> Option<Value> { self.method("get_session_stats",json!({})).ok().and_then(|stats| Self::usage_of(&stats)) }
    fn context(&self) -> Option<Value> { self.context_with(true) }
    /// Pi's parts are counted over every message it holds: once a turn, not while one goes.
    fn context_quick(&self) -> Option<Value> { self.context_with(false) }
    fn todos(&self) -> Vec<TodoItem> {
        let state = self.method("get_state",json!({})).ok().or_else(|| self.cached_state());
        if !self.omp && let Some(todos) = self.persisted_todos() { return todos }
        if self.omp {
            state.and_then(|state| state.get("todoPhases").and_then(Value::as_array).cloned()).map(|phases| {
                let mut out = Vec::new();
                for phase in phases {
                    let name = phase.get("name").and_then(Value::as_str);
                    for task in phase.get("tasks").and_then(Value::as_array).into_iter().flatten() {
                        let Some(text) = task.get("content").and_then(Value::as_str) else { continue };
                        out.push(TodoItem { text: text.chars().take(500).collect(), status: task.get("status").and_then(Value::as_str).unwrap_or("pending").to_string(), phase: name.map(str::to_string) });
                    }
                }
                out.truncate(100);
                out
            }).unwrap_or_default()
        } else {
            let messages = self.method("get_messages",json!({})).ok().and_then(|data| data.get("messages").and_then(Value::as_array).cloned()).unwrap_or_default();
            for message in messages.iter().rev() {
                if message.get("role").and_then(Value::as_str) != Some("toolResult") || message.get("toolName").and_then(Value::as_str) != Some("todo") || message.get("isError").and_then(Value::as_bool) == Some(true) { continue }
                let list = crate::todos::normalize(message.get("details").unwrap_or(&Value::Null));
                if !list.is_empty() { return list }
            }
            Vec::new()
        }
    }
    fn commands(&self) -> Vec<Value> {
        self.method(if self.omp { "get_available_commands" } else { "get_commands" },json!({})).ok().and_then(|data| data.get("commands").and_then(Value::as_array).cloned()).unwrap_or_default().into_iter().filter_map(|command| {
            let name = command.get("name").and_then(Value::as_str)?;
            let mut out = json!({"name":name,"source":command.get("source").and_then(Value::as_str).unwrap_or(if self.omp { "builtin" } else { "extension" })});
            for key in ["description","hint"] { if let Some(value) = command.get(key).and_then(Value::as_str) { out[key] = json!(value); } }
            if let Some(hint) = command.get("input").and_then(|input| input.get("hint")).and_then(Value::as_str) { out["hint"] = json!(hint); }
            Some(out)
        }).collect()
    }
    fn respond(&self, request_id: &str, answer: Value) {
        if self.fold.lock().ok().is_some_and(|fold| !fold.pending.contains(request_id)) { return }
        let mut fields = json!({"id":request_id});
        match answer.get("kind").and_then(Value::as_str) {
            Some("cancel") => fields["cancelled"] = json!(true),
            Some("confirm") => fields["confirmed"] = json!(answer.get("confirmed").cloned().unwrap_or(json!(false))),
            Some("form") => fields["data"] = answer.get("data").cloned().unwrap_or(json!({})),
            _ => fields["value"] = answer.get("value").cloned().unwrap_or(Value::String(String::new())),
        }
        self.rpc.send("extension_ui_response",fields);
        if let Ok(mut fold) = self.fold.lock() { fold.pending.remove(request_id); fold.forms.remove(request_id); }
    }
    fn form_html(&self, request_id: &str) -> Option<String> { self.fold.lock().ok()?.forms.get(request_id).cloned() }
    fn rewind(&self, turn: u64, text: String, images: Vec<Value>) -> bool {
        if !self.commands().iter().any(|command| command.get("name").and_then(Value::as_str) == Some("rewind-to")) { return false }
        if self.method("prompt",json!({"message":format!("/rewind-to {turn}")})).is_err() { return false }
        let history = self.method("get_messages",json!({})).ok().and_then(|data| data.get("messages").and_then(Value::as_array).cloned()).unwrap_or_default();
        let count = history.iter().filter(|message| message.get("role").and_then(Value::as_str) == Some("user")).count() as u64;
        if count != turn.saturating_sub(1) { return false }
        if self.omp {
            let model = self.method("get_state",json!({})).ok().and_then(|state| crate::pi_events::model_info(state.get("model")?,true)).and_then(|model| model.get("key").and_then(Value::as_str).map(str::to_string));
            if let Ok(mut fold) = self.fold.lock() { fold.unrecorded_model = model.or(fold.unrecorded_model.take()); }
        }
        self.prompt_with_images(text,None,images);
        true
    }
    fn raw_tool_names(&self) -> bool { true }
    fn history(&self) -> Vec<Value> {
        let messages = self.method("get_messages",json!({})).ok().and_then(|data| data.get("messages").and_then(Value::as_array).cloned()).unwrap_or_default();
        // A page a script published is an entry of its own; asked for only when there is a script to show it on.
        let pages = if !self.omp && crate::history::has_script(&messages) { self.method("get_entries",json!({})).ok().map(|answer| crate::history::script_pages(&answer)).unwrap_or_default() } else { Vec::new() };
        crate::history::messages_items(&messages,&pages)
    }
}

impl PiChat {
    fn read_models(&self) -> Result<Vec<Value>, String> {
        Ok(self.method("get_available_models",json!({}))?.get("models").and_then(Value::as_array).into_iter().flatten().filter_map(|model| crate::pi_events::model_info(model,self.omp)).collect())
    }
    /// The levels of the model in use; None when the child could not say.
    fn read_levels(&self) -> Option<Vec<String>> {
        let answer = self.method("get_available_thinking_levels",json!({})).ok()?;
        Some(answer.get("levels")?.as_array()?.iter().filter_map(|level| level.as_str().map(str::to_string)).collect())
    }
    fn ensure_config(&self) -> Result<(), String> {
        if self.fold.lock().ok().is_some_and(|fold| fold.state.is_some() && fold.models.is_some() && fold.levels.is_some()) { return Ok(()) }
        let state = self.method("get_state",json!({}))?;
        if self.fold.lock().ok().is_some_and(|fold| fold.models.is_none()) {
            let models = self.read_models()?;
            if let Ok(mut fold) = self.fold.lock() { fold.models = Some(models); }
        }
        if self.fold.lock().ok().is_some_and(|fold| fold.levels.is_none()) {
            let levels = self.read_levels().unwrap_or_default();
            if let Ok(mut fold) = self.fold.lock() { fold.levels = Some(levels); }
        }
        // Cache the authoritative initial snapshot. The open coordinator publishes configuration
        // once after models exist; get_state responses do not need a duplicate partial Config.
        if let Ok(mut fold) = self.fold.lock() {
            fold.state = Some(state);
            fold.models_pending = false;
        }
        Ok(())
    }

    fn context_with(&self, parts: bool) -> Option<Value> {
        // omp's state carries the figure; Pi's is only in its session stats.
        let state = if self.omp { self.method("get_state",json!({})).ok().or_else(|| self.cached_state())? } else { self.method("get_session_stats",json!({})).ok()? };
        let Some(usage) = state.get("contextUsage").filter(|usage| usage.is_object()) else { return Some(Value::Null) };
        let mut out = json!({"tokens":usage.get("tokens"),"window":usage.get("contextWindow"),"percent":usage.get("percent").filter(|percent| percent.is_number()).cloned().or_else(|| usage.get("tokens").and_then(Value::as_f64).zip(usage.get("contextWindow").and_then(Value::as_f64)).filter(|(_,window)| *window > 0.0).map(|(tokens,window)| json!(tokens/window*100.0)))});
        if self.omp && state.get("isSettled").and_then(Value::as_bool) == Some(true) {
            if let Some(categories) = self.context_report() { out["categories"] = json!(categories); }
        } else if !self.omp && parts {
            let messages = self.method("get_messages",json!({})).ok().and_then(|messages| messages.get("messages").cloned()).unwrap_or_else(||json!([]));
            out["categories"] = json!(context_categories(messages.as_array().map_or(&[] as &[_],Vec::as_slice)));
        }
        Some(out)
    }
    /// `/context` is checked as an omp builtin first: an extension of that name must not generate a turn.
    fn context_report(&self) -> Option<Vec<Value>> {
        let builtin = self.commands().iter().any(|command| command.get("name").and_then(Value::as_str) == Some("context") && command.get("source").and_then(Value::as_str) == Some("builtin"));
        if !builtin { return None }
        let answer = self.method("prompt",json!({"message":"/context"})).ok()?;
        // A builtin runs locally and says so; anything else is a model turn and must not be read as a report.
        if answer.get("agentInvoked").and_then(Value::as_bool) != Some(false) { return None }
        // A command's output may arrive just after its acceptance answer; bounded, never a 5 s stall.
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        loop {
            let text = self.fold.lock().ok()?.command_outputs.join("\n\n");
            if let Some(report) = parse_context_report(&text) {
                if let Ok(mut fold) = self.fold.lock() { fold.command_outputs.clear(); }
                return Some(report);
            }
            if std::time::Instant::now() >= deadline { return None }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

fn parse_context_report(text: &str) -> Option<Vec<Value>> {
    let mut plain = String::new();
    let mut escaped = false;
    for ch in text.chars() {
        if escaped {
            if ch.is_ascii_alphabetic() { escaped = false; }
        } else if ch == '\x1b' { escaped = true; } else { plain.push(ch); }
    }
    if !plain.lines().any(|line| line.starts_with("Context window: ")) { return None }
    let mut out = Vec::new();
    for line in plain.lines() {
        if !line.starts_with("  ") { continue }
        let trimmed = line.trim();
        let Some(open) = trimmed.find('[') else { continue };
        let label = trimmed[..open].trim();
        if label == "Free" || label.starts_with("Auto-compact") { continue }
        let suffix = trimmed.rsplit_once(']')?.1;
        let number = suffix.split_whitespace().find_map(|word| word.parse::<u64>().ok())?;
        if !suffix.trim_end().ends_with("tokens") { continue }
        out.push(json!({"id":label.to_ascii_lowercase().split(|ch:char| !ch.is_ascii_alphanumeric()).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-"),"label":label,"tokens":number}));
    }
    (!out.is_empty()).then_some(out)
}

fn context_categories(messages: &[Value]) -> Vec<Value> {
    let mut base = String::new();
    let mut sections = std::collections::BTreeMap::<String,String>::new();
    let mut tools = std::collections::BTreeMap::<String,Value>::new();
    let mut chars = 0;
    for message in messages {
        if message.get("role").and_then(Value::as_str) == Some("system") {
            if let Some(content) = message.get("content").and_then(Value::as_str) { base = content.to_string(); }
            for (name,text) in message.get("sections").and_then(Value::as_object).into_iter().flatten() { if text.is_null() { sections.remove(name); } else { sections.insert(name.clone(),text.as_str().map(str::to_string).unwrap_or_else(|| text.to_string())); } }
            for tool in message.get("toolsAdded").and_then(Value::as_array).into_iter().flatten() { if let Some(name) = tool.get("name").and_then(Value::as_str) { tools.insert(name.to_string(),tool.clone()); } }
            for tool in message.get("toolsRemoved").and_then(Value::as_array).into_iter().flatten() { if let Some(name) = tool.get("name").and_then(Value::as_str) { tools.remove(name); } }
        } else if let Some(summary) = message.get("summary").and_then(Value::as_str) { chars += summary.encode_utf16().count();
        } else {
            match message.get("content") {
                Some(Value::String(text)) => chars += text.encode_utf16().count(),
                Some(Value::Array(blocks)) => for block in blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("text") => chars += block.get("text").and_then(Value::as_str).unwrap_or("").encode_utf16().count(),
                        Some("thinking") => chars += block.get("thinking").and_then(Value::as_str).unwrap_or("").encode_utf16().count(),
                        Some("toolCall") => chars += block.get("name").and_then(Value::as_str).unwrap_or("").encode_utf16().count() + block.get("arguments").unwrap_or(&json!({})).to_string().encode_utf16().count(),
                        Some("image") => chars += 4800,
                        _ => {}
                    }
                },
                _ => {}
            }
        }
    }
    let prompt_chars = base.encode_utf16().count() + sections.values().map(|text| text.encode_utf16().count()).sum::<usize>();
    let tool_chars = if tools.is_empty() { 0 } else { serde_json::to_string(&tools.values().collect::<Vec<_>>()).unwrap_or_default().encode_utf16().count() };
    vec![json!({"id":"system","label":"System prompt","tokens":prompt_chars.div_ceil(4)}),json!({"id":"tools","label":"Tool definitions","tokens":tool_chars.div_ceil(4)}),json!({"id":"messages","label":"Messages","tokens":chars.div_ceil(4)})]
}

/// The process-independent launch configuration for Pi, omp, or the contained Awui subclass.
pub struct PiAdapter {
    id: String,
    display_name: String,
    pub program: String,
    args: Vec<String>,
    env: awui_core::user_config::EnvMap,
    meta_cache: Mutex<crate::jsonl::FoldStore<crate::pi_sessions::PiMetaFold>>,
    resume_paths: Mutex<std::collections::HashMap<(PathBuf,String),PathBuf>>,
    /// A bounded id-to-file index per store root, so a resume, preview, search or usage lookup
    /// does not walk the whole store per row. Every hit is checked to still exist; a miss falls
    /// back to the walk and refreshes the index.
    file_index: Mutex<std::collections::HashMap<PathBuf, std::collections::HashMap<String, PathBuf>>>,
    /// A generated isolated agent directory overrides any inherited Pi account/session directory.
    isolated_agent: Option<PathBuf>,
    hidden: Mutex<std::collections::BTreeSet<String>>,
}

impl PiAdapter {
    pub fn new() -> PiAdapter {
        Self::with_parts("pi","Pi",std::env::var("PI_BIN").ok().filter(|bin| !bin.is_empty()).unwrap_or_else(|| "pi".to_string()),vec!["--mode".to_string(),"rpc".to_string()],Default::default(),None)
    }
    pub fn with_launch(id: &str, launch: Option<&awui_core::user_config::LaunchSetting>) -> PiAdapter {
        let mut args = launch.map(|launch| launch.args.clone()).unwrap_or_default();
        args.extend(if id == "omp" { ["--mode".to_string(),"rpc-ui".to_string()] } else { ["--mode".to_string(),"rpc".to_string()] });
        Self::with_parts(id,if id == "pi" { "Pi" } else { "omp" },launch.and_then(|launch| launch.command.clone()).unwrap_or_else(|| id.to_string()),args,launch.map(|launch| launch.env.clone()).unwrap_or_default(),None)
    }
    /// The read-only Awui chat surface uses Pi's command, not its unrestricted launch arguments.
    pub fn awui(state_dir: &Path, pi_command: Option<&str>) -> PiAdapter {
        let program = pi_command.map(str::to_string).or_else(|| std::env::var("PI_BIN").ok()).unwrap_or_else(|| "pi".to_string());
        Self::with_parts("awui","Awui",program,vec!["--mode".to_string(),"rpc".to_string()],Default::default(),Some(state_dir.join("awui-agent")))
    }
    fn with_parts(id: &str, display_name: &str, program: String, args: Vec<String>, env: awui_core::user_config::EnvMap, isolated_agent: Option<PathBuf>) -> PiAdapter {
        PiAdapter { id: id.to_string(), display_name: display_name.to_string(), program, args, env, meta_cache: Mutex::new(crate::jsonl::FoldStore::from_environment(if id == "omp" { "omp-meta" } else { "pi-meta" },crate::pi_sessions::META_FOLD_SHAPE)), resume_paths: Mutex::new(std::collections::HashMap::new()), file_index: Mutex::new(std::collections::HashMap::new()), isolated_agent, hidden: Mutex::new(Default::default()) }
    }
    pub fn agent_dir(&self) -> Option<PathBuf> { self.isolated_agent.clone() }
    fn is_omp(&self) -> bool { awui_core::user_config::instance_base_of(&self.id).unwrap_or(&self.id) == "omp" }
    fn is_awui(&self) -> bool { self.id == "awui" }
    fn own(&self, name: &str) -> Option<String> { self.env.0.iter().find(|(key,_)| key == name).map(|(_,value)| value.clone()).filter(|value| !value.is_empty()) }
    fn agent_root(&self) -> Option<PathBuf> {
        if let Some(agent) = &self.isolated_agent { return Some(agent.clone()) }
        let own = |name: &str| self.own(name).or_else(|| std::env::var(name).ok()).filter(|value| !value.is_empty());
        if self.is_omp() {
            if let Some(dir) = own("OMP_AGENT_DIR") { return Some(PathBuf::from(dir)) }
            std::env::var("HOME").ok().map(|home| PathBuf::from(home).join(".omp/agent"))
        } else if let Some(dir) = own("PI_CODING_AGENT_DIR") { Some(PathBuf::from(dir)) }
        else { std::env::var("HOME").ok().map(|home| PathBuf::from(home).join(".pi/agent")) }
    }
    pub fn session_root(&self) -> Option<PathBuf> {
        if let Some(agent) = &self.isolated_agent { return Some(agent.join("sessions")) }
        if self.is_omp() {
            if let Some(dir) = self.own("OMP_SESSION_DIR").or_else(|| std::env::var("OMP_SESSION_DIR").ok()).filter(|dir| !dir.is_empty()) { return Some(PathBuf::from(dir)) }
        } else if let Some(dir) = self.own("PI_CODING_AGENT_SESSION_DIR").or_else(|| std::env::var("PI_CODING_AGENT_SESSION_DIR").ok()).filter(|dir| !dir.is_empty()) { return Some(PathBuf::from(dir)) }
        Some(self.agent_root()?.join("sessions"))
    }
    fn session_override(&self, cwd: &Path) -> Option<PathBuf> {
        if let Some(agent) = &self.isolated_agent { return crate::launch::session_dir(cwd,Some(&agent.to_string_lossy())) }
        if self.is_omp() { return Some(self.session_root()?.join(crate::launch::session_dir(cwd, None)?)) }
        let explicit = self.own("PI_CODING_AGENT_SESSION_DIR");
        if let Some(dir) = explicit { return Some(PathBuf::from(dir)) }
        self.agent_root().and_then(|root| crate::launch::session_dir(cwd,Some(&root.to_string_lossy())))
    }
    fn file_for(&self, cwd: &Path, native_id: &str) -> Option<PathBuf> {
        if let Ok(mut paths) = self.resume_paths.lock()
            && let Some(path) = paths.get(&(cwd.to_path_buf(),native_id.to_string())).cloned()
        {
            // A cached path that vanished (an older index) falls through to a fresh lookup.
            if path.is_file() { return Some(path) }
            paths.remove(&(cwd.to_path_buf(),native_id.to_string()));
        }
        let root = self.session_root()?;
        // An explicit Pi session directory replaces the per-project default, even when both exist.
        // omp's custom root can instead hold a flat file or a project bucket, so search the root itself.
        let dir = if self.is_omp() { Some(root.clone()) } else {
            self.own("PI_CODING_AGENT_SESSION_DIR").or_else(|| std::env::var("PI_CODING_AGENT_SESSION_DIR").ok()).filter(|dir| !dir.is_empty()).map(PathBuf::from)
                .or_else(|| self.session_override(cwd).filter(|dir| dir.is_dir()))
        };
        let found = if let Some(dir) = dir {
            self.indexed_file(&dir, native_id).or_else(|| self.indexed_file(&root, native_id))
        } else {
            self.indexed_file(&root, native_id)
        };
        if let Some(path) = &found
            && let Ok(mut paths) = self.resume_paths.lock()
        {
            paths.insert((cwd.to_path_buf(),native_id.to_string()),path.clone());
        }
        found
    }

    /// One session file under a store root, through a bounded id-to-path index that is checked
    /// for existence and falls back to walking the store on a miss.
    fn indexed_file(&self, root: &Path, native_id: &str) -> Option<PathBuf> {
        if let Ok(index) = self.file_index.lock()
            && let Some(found) = index.get(root).and_then(|bucket| bucket.get(native_id))
        {
            if found.is_file() { return Some(found.clone()); }
        }
        let found = crate::pi_sessions::session_file(root, native_id)?;
        if let Ok(mut index) = self.file_index.lock() {
            // Bound: one entry per store root, each capped at 2048 ids.
            if index.len() >= 32 && !index.contains_key(root) {
                if let Some(oldest) = index.keys().next().cloned() { index.remove(&oldest); }
            }
            let bucket = index.entry(root.to_path_buf()).or_default();
            if bucket.len() >= 2048 { bucket.clear(); }
            bucket.insert(native_id.to_string(), found.clone());
        }
        Some(found)
    }

    fn spawn_args(&self, cwd: &Path, resume: Option<&str>, options: &OpenChat) -> Vec<String> {
        let mut args = self.args.clone();
        let read_only = options.read_only;
        if self.is_omp() && !read_only && options.permission_mode.as_deref() == Some("yolo") {
            args.push("--approval-mode=yolo".into());
        }
        if !read_only {
            for file in ["rewind-to.ts","render-html.ts"] { push_extension(&mut args,file); }
        }
        if self.is_awui() {
            for file in ["render-html.ts","eval-python.ts"] { push_extension(&mut args,file); }
        }
        if !read_only || self.is_awui() {
            if options.tool_env.as_ref().is_some_and(|env| env.iter().any(|(name,_)| name == "AWUI_ORCH_TOKEN")) { push_extension(&mut args,"orchestrate.ts"); }
        }
        if self.is_omp() && options.tool_env.as_ref().is_some_and(|env| env.iter().any(|(name,_)| name == "AWUI_ORCH_TOKEN")) {
            args.extend(["--append-system-prompt".to_string(),orchestration_instructions()]);
        }
        // The harness's own read-only settings are last; config.yml cannot loosen them.
        if options.read_only && !self.is_awui() { args.extend(if self.is_omp() { OMP_READ_ONLY_ARGS.map(str::to_string) } else { PI_READ_ONLY_ARGS.map(str::to_string) }); }
        if self.is_awui() { args.extend(["--exclude-tools".to_string(),AWUI_WRITE_TOOLS.to_string()]); }
        if self.is_omp() {
            args.extend(["--cwd".to_string(),cwd.to_string_lossy().to_string()]);
            // By its file where awui can see it: omp looks an id up only in the folder it names after the
            // project now, so a session an older omp filed under another name was "not found".
            if let Some(id) = resume { args.extend(["--resume".to_string(),self.file_for(cwd,id).map_or_else(|| id.to_string(),|file| file.to_string_lossy().to_string())]); }
        } else {
            if let Some(dir) = self.session_override(cwd) { args.extend(["--session-dir".to_string(),dir.to_string_lossy().to_string()]); }
            if let Some(id) = resume {
                args.push("--session".to_string());
                args.push(self.file_for(cwd,id).map_or_else(|| id.to_string(),|file| file.to_string_lossy().to_string()));
            }
        }
        args
    }
    fn omp_accounts(&self, cwd: &Path) -> Option<Vec<Value>> {
        if !self.is_omp() { return None }
        if self.program.is_empty() { return Some(Vec::new()) }
        let catalog = self.project_catalog(cwd)?;
        let mut providers = std::collections::BTreeSet::new();
        for provider in catalog.get("models").and_then(Value::as_array).into_iter().flatten().filter_map(|model| model.get("provider").and_then(Value::as_str)) {
            if !provider.is_empty() && provider.chars().count() <= 64 && provider.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) && provider.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { providers.insert(provider.to_string()); }
        }
        let environment = crate::launch::child_env(&self.env.0);
        let mut result = Vec::new();
        for provider in providers {
            let args = vec!["token".to_string(), provider.clone(), "--list".to_string()];
            let output = match awui_core::process::bounded_with_environment(&Path::new(&self.program), &args, std::time::Duration::from_secs(15), environment.iter().cloned()) { Ok(output) => output, Err(_) => continue };
            if !output.status.success() { continue }
            result.extend(awui_core::accounts::parse_provider_list(&provider, &String::from_utf8_lossy(&output.stdout)));
        }
        Some(result)
    }

    pub fn spawn_env(&self, cwd: &Path, options: &OpenChat) -> Vec<(String,String)> {
        let mut own: Vec<(String,String)> = self.env.0.clone().into_iter().filter(|(name,_)| {
            if name.starts_with("PI_CODING_AGENT_") { return false }
            !self.is_omp() || !matches!(name.as_str(),"OMP_AGENT_DIR"|"OMP_SESSION_DIR")
        }).collect();
        if !self.is_omp()
            && let Some(agent) = self.own("PI_CODING_AGENT_DIR").or_else(|| std::env::var("PI_CODING_AGENT_DIR").ok()).filter(|dir| !dir.is_empty())
        { own.push(("PI_CODING_AGENT_DIR".to_string(),agent)); }
        if self.is_omp() {
            own.retain(|(name,_)| !matches!(name.as_str(),"PI_CODING_AGENT_DIR"|"PI_CODING_AGENT_SESSION_DIR"));
            for (omp,pi) in [("OMP_AGENT_DIR","PI_CODING_AGENT_DIR"),("OMP_SESSION_DIR","PI_CODING_AGENT_SESSION_DIR")] {
                if let Some(value) = self.own(omp) { own.push((pi.to_string(),value)); }
            }
        }
        if self.is_awui() {
            own.retain(|(name,_)| !matches!(name.as_str(),"PI_CODING_AGENT_DIR"|"PI_CODING_AGENT_SESSION_DIR"));
            if let Some(agent) = &self.isolated_agent { own.push(("PI_CODING_AGENT_DIR".to_string(),agent.to_string_lossy().to_string())); }
        } else if let Some(dir) = self.session_override(cwd) { own.push(("PI_CODING_AGENT_SESSION_DIR".to_string(),dir.to_string_lossy().to_string())); }
        let mut env = crate::launch::child_env(&own);
        for (name,value) in options.tool_env.clone().unwrap_or_default() {
            if !matches!(name.as_str(),"AWUI_RENDER_TOKEN"|"AWUI_RENDER_URL"|"AWUI_RENDER_TOOLS_FILE"|"AWUI_ORCH_TOKEN"|"AWUI_ORCH_URL"|"AWUI_ORCH_TOOLS_FILE"|"PI_BOOK") { continue }
            if let Some(existing) = env.iter_mut().find(|(own,_)| own == &name) { existing.1 = value.clone(); } else { env.push((name.clone(),value.clone())); }
        }
        env
    }
    fn spawn_reader(&self, rpc: &Arc<PiRpc>, stdout: std::process::ChildStdout, fold: &Arc<Mutex<crate::pi_events::PiFold>>, events: tokio::sync::mpsc::UnboundedSender<HarnessEvent>) {
        let answers = Arc::clone(&rpc.answers);
        let shared = Arc::clone(fold);
        let sender = events.clone();
        let omp = self.is_omp();
        // The pipe closes when the child goes away. A disposed chat kills its child on purpose,
        // so only a child nobody closed is a failure (the reference's `disposed` guard).
        let supervisor = Arc::downgrade(rpc);
        std::thread::spawn(move || {
            let refused = std::sync::atomic::AtomicBool::new(false);
            crate::pi_rpc::read_records(stdout,answers,omp,|record| {
            if omp && record.get("type").and_then(Value::as_str) == Some("ready") { return Vec::new() }
            if omp && let Some(model) = refused_model(record) && let Ok(mut fold) = shared.lock() && fold.state.is_none() {
                // The open coordinator starts it again on another model: this exit is not the chat's end.
                fold.refused_model = Some(model);
                refused.store(true,std::sync::atomic::Ordering::SeqCst);
                return Vec::new();
            }
            if record.get("type").and_then(Value::as_str) == Some("command_output") {
                if let Ok(mut fold) = shared.lock() {
                    let text = record.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                    fold.command_outputs.push(text);
                }
                return Vec::new();
            }
            if record.get("type").and_then(Value::as_str) == Some("response") && record.get("command").and_then(Value::as_str) == Some("get_state") {
                if let Some(state) = record.get("data") && let Ok(mut fold) = shared.lock() { return fold.state_event(state); }
            }
            let events = shared.lock().map(|mut fold| fold.record(record,omp)).unwrap_or_default();
            events.into_iter().filter(|event|
                !matches!(event, HarnessEvent::ToolImages { tool_call_id, .. } if tool_call_id.is_empty())
            ).collect()
            },sender);
            if let Some(rpc) = supervisor.upgrade()
                && !rpc.is_closed()
                && !refused.load(std::sync::atomic::Ordering::SeqCst)
            {
                let _ = events.send(HarnessEvent::Fatal { message:format!("{} stopped unexpectedly ({})",if omp { "omp" } else { "pi" },rpc.exit_description()) });
            }
        });
    }
    fn detached_chat(&self, _options: &OpenChat, reason: String) -> (Box<dyn LiveChat>,tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let sender_events = tokio::sync::mpsc::unbounded_channel();
        let _ = sender_events.0.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: reason });
        let _ = sender_events.0.send(HarnessEvent::Settled);
        let chat = PiChat { rpc: PiRpc::detached(), fold:Arc::new(Mutex::new(crate::pi_events::PiFold::default())),omp:self.is_omp(),sessions:self.session_root(),events:sender_events.0.clone(),ready:Arc::new((Mutex::new(false),std::sync::Condvar::new())) };
        (Box::new(chat),sender_events.1)
    }
}

/// omp's own word that it will not open a session because its saved model is gone: the last thing it says
/// before it exits with status 1.
fn refused_model(record: &Value) -> Option<String> {
    if record.get("type").and_then(Value::as_str) != Some("notice") || record.get("source").and_then(Value::as_str) != Some("session-model-restore") { return None }
    record.get("message").and_then(Value::as_str)?.strip_prefix("Could not restore model ").map(|model| model.trim().to_string())
}

/// Starts a child again behind the same chat, on another model.
struct Reopen { adapter: PiAdapter, args: Vec<String>, env: Vec<(String,String)>, cwd: PathBuf }
impl Reopen {
    /// Open the session on the model a new one would start on, which omp itself picks from what is available when
    /// the configured default is gone too. Err says why it could not; a failed open that was not about a model is None.
    fn on_another_model(&self, chat: &PiChat) -> Option<Result<(),String>> {
        // A write can fail before the reader has taken the child's last words.
        if !chat.rpc.has_ended(std::time::Duration::from_secs(2)) { return None }
        let gone = chat.fold.lock().ok()?.refused_model.take()?;
        Some(self.start(chat,&gone))
    }
    fn start(&self, chat: &PiChat, gone: &str) -> Result<(),String> {
        let model = self.adapter.default_model(&self.cwd).and_then(|default| default.get("model").and_then(Value::as_str).map(str::to_string))
            .ok_or_else(|| format!("this session's model ({gone}) is not available any more, and omp has no other model to use"))?;
        let mut args = self.args.clone();
        args.extend(["--model".to_string(),model.clone()]);
        let stdout = chat.rpc.respawn(&self.adapter.program,&args,&self.cwd,&self.env)?;
        self.adapter.spawn_reader(&chat.rpc,stdout,&chat.fold,chat.events.clone());
        negotiate(&chat.rpc);
        chat.ensure_config()?;
        if let Ok(mut fold) = chat.fold.lock() { fold.unrecorded_model = Some(model.clone()); }
        // A handed-off session's seed names awui's placeholder model: nothing the person chose went away.
        if gone != "handoff/handoff" { let _ = chat.events.send(HarnessEvent::Notice { level: NoticeLevel::Info, text: format!("This session's model ({gone}) is not available any more, so it opened on {model}.") }); }
        Ok(())
    }
}

/// Ask for omp's large-record protocol without holding the open back.
fn negotiate(rpc: &Arc<PiRpc>) {
    let rpc = Arc::clone(rpc);
    std::thread::spawn(move || { let _ = rpc.call_timeout("negotiate_protocol",json!({"protocolVersion":2}),std::time::Duration::from_secs(30)); });
}

impl PiAdapter {
    /// The launch alone, for a child started off the caller's thread: no caches, no hidden sessions.
    fn launcher(&self) -> PiAdapter {
        PiAdapter { id: self.id.clone(), display_name: self.display_name.clone(), program: self.program.clone(), args: self.args.clone(), env: self.env.clone(), meta_cache: Mutex::new(crate::jsonl::FoldStore::new("omp-meta",crate::pi_sessions::META_FOLD_SHAPE)), resume_paths: Default::default(), file_index: Mutex::new(std::collections::HashMap::new()), isolated_agent: self.isolated_agent.clone(), hidden: Default::default() }
    }
    /// A no-session child supplies the start screen only; it never creates a writer to a live session.
    fn probe_catalog(&self, cwd: &Path) -> Option<Value> {
        let mut args = self.args.clone();
        args.push("--no-session".to_string());
        if let Some(dir) = self.session_override(cwd) { args.extend(["--session-dir".to_string(),dir.to_string_lossy().to_string()]); }
        let (rpc,stdout) = PiRpc::spawn(&self.program,&args,cwd,&self.spawn_env(cwd,&OpenChat::default())).ok()?;
        let answers = Arc::clone(&rpc.answers);
        let reader = std::thread::spawn(move || {
            let (events,_) = tokio::sync::mpsc::unbounded_channel();
            crate::pi_rpc::read_records(stdout,answers,false, |_|Vec::new(),events);
        });
        if self.is_omp() { let _ = rpc.call("negotiate_protocol",json!({"protocolVersion":2})); }
        let available = rpc.call("get_available_models",json!({})).ok();
        let models = available.and_then(|answer| answer.get("models").and_then(Value::as_array).cloned()).map(|models| models.into_iter().filter_map(|model| crate::pi_events::model_info(&model,self.is_omp())).collect::<Vec<_>>()).unwrap_or_default();
        let levels = rpc.call("get_available_thinking_levels",json!({})).ok().and_then(|answer| answer.get("levels").cloned()).unwrap_or_else(||json!([]));
        let state = rpc.call("get_state",json!({})).ok();
        rpc.kill();
        let _ = reader.join();
        Some(json!({"models":models,"thinkingLevels":levels,"defaultModel":state.and_then(|state| crate::session_files::default_model_of(&state))}))
    }
}

impl Adapter for PiAdapter {
    fn supports_idle_resume(&self) -> bool { !self.is_awui() }
    fn id(&self) -> &str { &self.id }
    fn display_name(&self) -> &str { &self.display_name }
    fn capabilities(&self) -> Capabilities {
        let extension = |name: &str| extension_file(name).is_some();
        Capabilities {
            supports_steer: true, supports_follow_up: true, supports_thinking_level: true, supports_compact: true,
            supports_extensions: extension("render-html.ts"), supports_interactive_requests: true, supports_rename: true, supports_model_selection: true,
            supports_fork: !self.is_awui(), supports_branches: !self.is_awui(), supports_read_only_open: true, read_only_harness: self.is_awui(), supports_account_selection: self.is_omp(),
            supports_handoff: !self.is_awui(), supports_rewind: !self.is_awui() && extension("rewind-to.ts"), supports_html_render: extension("render-html.ts"), supports_queue_edit: true,
            read_only_steering: false,
            supports_permission_mode: false, supports_thinking_default: false, supports_agent_selection: false, supports_resume_command: false, supports_project_folders: !self.is_awui(), web_only: self.is_awui(), jobs_survive_restart: false,
        }
    }
    fn discover(&self) -> HarnessStatus {
        let missing = if self.is_omp() { "The omp CLI is not installed. Install omp, run it once, and log in." } else { "The pi CLI is not installed. Install pi, run it once, and log in." };
        crate::version::probe(self.status(), &self.program, &[], crate::launch::child_env(&self.env.0), missing)
    }
    fn status(&self) -> HarnessStatus { let mut status = HarnessStatus { id:self.id.clone(),display_name:self.display_name.clone(),base_id:awui_core::user_config::instance_base_of(&self.id).map(str::to_string),available:true,version:None,version_detail:None,reason:None,warnings:Vec::new(),capabilities:self.capabilities(),overrides:serde_json::Map::new(),accent:"link".to_string() }; status.accent = if self.is_omp() || self.is_awui() { "thinking".to_string() } else { "link".to_string() }; status }
    fn hidden_session_ids(&self) -> std::collections::BTreeSet<String> { self.hidden.lock().map(|hidden| hidden.clone()).unwrap_or_default() }
    fn hide_session(&self, native_id: &str) { if let Ok(mut hidden) = self.hidden.lock() { hidden.insert(native_id.to_string()); } }
    fn bind_state_dir(&self, dir: &Path) { remember_extension_dir(dir.join("extensions")); if let Ok(mut cache) = self.meta_cache.lock() { cache.bind(dir); } }
    fn recent_sessions(&self, roots: &[PathBuf], limit: usize) -> Vec<SessionRow> {
        let Some(root) = self.session_root() else { return Vec::new() };
        let Ok(mut cache) = self.meta_cache.lock() else { return Vec::new() };
        let hidden = self.hidden_session_ids();
        crate::pi_sessions::list_recent_sessions(&mut cache,&root,roots,limit + hidden.len(),self.is_omp()).into_iter().filter(|session| !hidden.contains(&session.id)).take(limit).map(|session| SessionRow { native_id: session.id,title: session.title,cwd: session.cwd,updated_at: session.updated_at }).collect()
    }
    fn awui_agent_dir(&self) -> Option<PathBuf> { self.agent_dir() }
    fn native_usage(&self, cwd: &Path, native_id: &str) -> Vec<crate::types::UsageEntry> {
        let Some(file) = self.file_for(cwd, native_id) else { return Vec::new() };
        let tag = cwd.to_string_lossy().to_string();
        if let Some(hit) = crate::file_cache::usage_get(&file, &tag) { return (*hit).clone(); }
        let before = crate::transcript_cache::stamp(&file);
        let Some(usage) = crate::pi_sessions::native_usage_file(&file, cwd) else { return Vec::new() };
        if let Some(before) = before {
            let bytes = usage.len() * 128;
            crate::file_cache::usage_put(&file, &tag, before, bytes, std::sync::Arc::new(usage.clone()));
        }
        usage
    }
    fn held_elsewhere(&self, native_id: &str) -> Result<bool,String> {
        if !self.is_omp() || native_id.is_empty() || native_id.chars().count() > 128 || !native_id.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch,'_'|'-'|'.')) { return Ok(false); }
        // Read-only probe: no takeover and no session-file mutation; an unavailable probe never blocks resume.
        let env = crate::launch::child_env(&self.env.0);
        let args = ["session".to_string(), "lease".to_string(), "--json".to_string(), "--".to_string(), native_id.to_string()];
        let output = awui_core::process::bounded_with_environment(std::path::Path::new(&self.program), &args, std::time::Duration::from_secs(2), env).map_err(|_|"omp lease probe unavailable".to_string())?;
        Ok(serde_json::from_slice::<Value>(&output.stdout).ok().and_then(|value| value.get("held").and_then(Value::as_array).map(|list| list.iter().any(|item| match item {
            Value::String(id) => id==native_id, Value::Object(row) => [row.get("id"),row.get("sessionId"),row.get("nativeId")].into_iter().flatten().any(|id| id.as_str()==Some(native_id)), _ => false,
        }))).unwrap_or(false))
    }
    fn history(&self, cwd: &Path, native_id: &str) -> Vec<Value> {
        self.transcript_shared(cwd, native_id).map(|items| (*items).clone()).unwrap_or_default()
    }
    fn earlier(&self, cwd: &Path, native_id: &str, at: Option<i64>) -> Vec<Value> {
        self.file_for(cwd, native_id).and_then(|file| crate::history::earlier_items_file(&file, at, self.is_omp()).ok()).unwrap_or_default()
    }
    fn transcript_shared(&self, cwd: &Path, native_id: &str) -> Option<std::sync::Arc<Vec<Value>>> {
        let file = self.file_for(cwd, native_id)?;
        // Reuse a preview parse of this file while its stamp holds (see transcript_cache).
        if let Some(cached) = crate::transcript_cache::get(&file) { return Some(cached.items); }
        let stamp = crate::transcript_cache::stamp(&file);
        // A failed read is not an empty session, so it is never kept as one.
        let items = (if self.is_omp() { crate::pi_sessions::omp_session_items_file(&file) } else { crate::pi_sessions::session_items_file(&file) }).ok()?;
        let items = std::sync::Arc::new(items);
        if let Some(stamp) = stamp { crate::transcript_cache::put(&file, stamp, items.clone(), None); }
        Some(items)
    }
    fn search_stamp(&self, cwd: &Path, native_id: &str) -> Option<String> {
        let file = self.file_for(cwd, native_id)?;
        crate::transcript_cache::stamp(&file).map(|(size, mtime)| format!("{size}:{mtime}"))
    }
    fn session_row(&self, cwd: &Path, native_id: &str) -> Option<crate::types::SessionRow> {
        let file = self.file_for(cwd, native_id)?;
        let mut fold = crate::pi_sessions::PiMetaFold::default();
        crate::jsonl::stream_lines(&file, |line| crate::pi_sessions::fold_meta_line(&mut fold, line)).ok()?;
        let session = crate::pi_sessions::finish_meta(fold, native_id)?;
        let title = if self.is_omp() {
            crate::pi_sessions::head_title(&file).unwrap_or(session.title)
        } else {
            session.title
        };
        Some(crate::types::SessionRow { native_id: session.id, title, cwd: session.cwd, updated_at: session.updated_at })
    }
    fn stored_title(&self, cwd: &Path, native_id: &str) -> Option<String> {
        let file = self.file_for(cwd,native_id)?;
        if self.is_omp() { crate::pi_sessions::head_title(&file) } else { crate::pi_sessions::given_name(&file) }
    }
    fn branches(&self, cwd: &Path, native_id: &str) -> Option<Vec<Value>> {
        let file = self.file_for(cwd,native_id)?;
        let entries = crate::session_files::read_entries(&file).ok()?;
        Some(crate::session_branches::session_branches(&entries))
    }
    fn seed_session(&self, cwd: &Path, seed: &crate::handoff::Seed) -> Result<String,String> {
        if !self.capabilities().supports_handoff { return Err("This harness cannot start a session from a transcript".into()); }
        // Pi's override is a project bucket (<agent>/sessions/--cwd--). The open path resolves
        // existing sessions below the sessions root; new seeds use the same bucket, never a flat root.
        let dir=self.session_override(cwd).or_else(||self.session_root()).ok_or_else(||"The harness has no native session directory".to_string())?;
        let id=crate::session_files::uuidv7(crate::chats::now_ms());
        let body=crate::session_files::seed_session_text(&id,&cwd.to_string_lossy(),crate::chats::now_ms(),&crate::handoff::session_entries(seed));
        if self.is_omp(){
            let file=dir.join(format!("{}_{}.jsonl",crate::session_files::session_file_timestamp(crate::chats::now_ms()),id));
            crate::session_files::link_new_session(&file,&body).map_err(|error|error.to_string())?;
            if let Ok(mut paths)=self.resume_paths.lock(){paths.insert((cwd.to_path_buf(),id.clone()),file);}
            return Ok(id);
        }
        crate::session_files::write_new_session(&dir,&crate::session_files::session_file_timestamp(crate::chats::now_ms()),&id,&body).map_err(|error| error.to_string())?;
        Ok(id)
    }
    fn fork_session(&self, cwd: &Path, native_id: &str, through_turns: u32) -> Result<String,String> { self.fork_impl(cwd,native_id,through_turns,None) }
    fn fork_branch(&self, cwd: &Path, native_id: &str, leaf_id: &str) -> Result<String,String> { self.fork_impl(cwd,native_id,0,Some(leaf_id)) }
    fn open_options(&self, _cwd: &Path) -> OpenChat {
        let (url,token) = tool_credentials();
        OpenChat { read_only: self.is_awui(), tool_env: Some([("AWUI_RENDER_URL".to_string(),url),("AWUI_RENDER_TOKEN".to_string(),token)].into_iter().filter(|(_,value)| !value.is_empty()).collect()), ..OpenChat::default() }
    }
    fn project_catalog(&self, cwd: &Path) -> Option<Value> { self.probe_catalog(cwd) }
    fn accounts(&self, cwd: &Path) -> Option<Vec<Value>> { self.omp_accounts(cwd) }
    fn default_model(&self, cwd: &Path) -> Option<Value> { self.probe_catalog(cwd)?.get("defaultModel").cloned() }
    fn open(&self, resume: Option<&str>, cwd: &Path, options: OpenChat) -> (Box<dyn LiveChat>,tokio::sync::mpsc::UnboundedReceiver<HarnessEvent>) {
        let mut options = options;
        if self.is_awui()
            && let Some(agent) = &self.isolated_agent
            && let Err(error) = self.mirror_litellm(agent)
        { return self.detached_chat(&options,error); }
        // No minted endpoint/token pair means no awui extension credentials. This deliberately
        // ignores a parent process's AWUI_* variables, even for a caller using the simple open path.
        if options.tool_env.is_none() { options.tool_env = Some(Vec::new()); }
        let args = self.spawn_args(cwd,resume,&options);
        let env = self.spawn_env(cwd,&options);
        let spawn = PiRpc::spawn(&self.program,&args,cwd,&env);
        let (rpc,stdout) = match spawn {
            Ok(spawn) => spawn,
            Err(error) => return self.detached_chat(&options,format!("{} could not start: {error}",self.display_name)),
        };
        if self.is_omp() { negotiate(&rpc); }
        let ready = Arc::new((Mutex::new(false),std::sync::Condvar::new()));
        let mut fold_state = crate::pi_events::PiFold::default();
        fold_state.session = resume.unwrap_or("").to_string();
        fold_state.models_pending = true;
        let fold = Arc::new(Mutex::new(fold_state));
        let (events,rx) = tokio::sync::mpsc::unbounded_channel();
        self.spawn_reader(&rpc,stdout,&fold,events.clone());
        let chat = Arc::new(PiChat { rpc:Arc::clone(&rpc),fold:Arc::clone(&fold),omp:self.is_omp(),sessions:self.session_root(),events:events.clone(),ready:Arc::clone(&ready) });
        let deferred = options.deferred;
        let (ready_tx,ready_rx) = std::sync::mpsc::channel();
        std::thread::spawn({
            let chat = Arc::new(PiChat{rpc:Arc::clone(&rpc),fold:Arc::clone(&fold),omp:self.is_omp(),sessions:self.session_root(),events:events.clone(),ready:ready.clone()});
            let events = events.clone();
            let reopen = (self.is_omp() && resume.is_some()).then(|| Reopen { adapter:self.launcher(),args,env,cwd:cwd.to_path_buf() });
            move || {
                let mut result = chat.ensure_config();
                if result.is_err() && let Some(again) = reopen.and_then(|reopen| reopen.on_another_model(&chat)) { result = again; }
                chat.publish_ready();
                ready_tx.send(result.is_ok()).ok();
                match result {
                    Ok(()) => {
                        let config = chat.fold.lock().map(|fold| fold.config()).unwrap_or(json!({}));
                        let _ = events.send(HarnessEvent::Config { config });
                        if deferred { let _ = events.send(HarnessEvent::Ready); }
                    }
                    Err(error) => {
                        let text = format!("{} failed to open its session: {error}",if chat.omp { "omp" } else { "pi" });
                        let _ = events.send(HarnessEvent::Fatal { message:text });
                        if deferred { let _ = events.send(HarnessEvent::Settled); }
                    }
                }
            }
        });
        if options.deferred {
            let _ = ready_rx;
        } else {
            // Ordinary creation remains a synchronous adapter open: its first snapshot has the model.
            let _ = ready_rx.recv_timeout(std::time::Duration::from_secs(30));

        }
        let _ = &events;
        if deferred {
            // The child is still starting; history has already been supplied by Adapter::history.
            return (Box::new(crate::deferred::DeferredChat::new(chat,ready)),rx);
        }
        (Box::new(crate::deferred::DeferredChat::new(chat,ready)),rx)
    }
}

impl PiAdapter {
    fn fork_impl(&self, cwd: &Path, native_id: &str, through_turns: u32, leaf_id: Option<&str>) -> Result<String,String> {
        if !self.capabilities().supports_fork { return Err("This harness does not support native forks".to_string()) }
        let source = self.file_for(cwd,native_id).ok_or_else(|| "Session not found in the harness's session list".to_string())?;
        let entries = crate::session_files::read_entries(&source).map_err(|error| error.to_string())?;
        let id = if self.is_omp() { crate::session_files::uuidv7(crate::chats::now_ms()) } else { crate::session_files::uuid_v4() };
        let body = crate::session_files::fork_session_text(&entries,through_turns,leaf_id,&id,crate::chats::now_ms(),&cwd.to_string_lossy(),native_id,!self.is_omp(),&source)?;
        let dir = source.parent().ok_or_else(|| "The session has no folder".to_string())?;
        crate::session_files::write_new_session(dir,&crate::session_files::session_file_timestamp(crate::chats::now_ms()),&id,&body).map_err(|error| error.to_string())?;
        Ok(id)
    }
}
/// Input refs become pi-ai ImageContent from their stored bytes. Inline bytes are preserved for direct callers.
fn prompt_fields(message: String, images: &[Value], stored: impl Fn(&str) -> Option<awui_core::image_store::StoredImage>) -> Result<Value,String> {
    let mut fields = json!({"message":message});
    let inline = images.iter().map(|image| {
        // The send route hands over a stored reference (`{id, mimeType}`), not ImageContent: only a block with neither is malformed.
        if image.get("data").and_then(Value::as_str).is_none() && image.get("id").and_then(Value::as_str).is_none() { return Err("the image attachment shape is not pi-ai ImageContent".to_string()) }
        let mime = image.get("mimeType").and_then(Value::as_str).unwrap_or("image/png");
        if let Some(data) = image.get("data").and_then(Value::as_str) { return Ok(json!({"type":"image","data":data,"mimeType":mime})) }
        let image = image.get("id").and_then(Value::as_str).and_then(&stored).ok_or_else(||"an attached image is no longer stored".to_string())?;
        Ok(json!({"type":"image","data":base64::Engine::encode(&base64::engine::general_purpose::STANDARD,image.bytes),"mimeType":image.mime_type}))
    }).collect::<Result<Vec<_>,_>>()?;
    if !inline.is_empty() { fields["images"] = Value::Array(inline); }
    Ok(fields)
}
fn image_fields(message: String, images: &[Value]) -> Result<Value,String> {
    prompt_fields(message,images,|id|awui_core::image_store::stored_image(id))
}


fn push_extension(args: &mut Vec<String>, file: &str) { if let Some(path) = extension_file(file) { args.extend(["-e".to_string(),path.to_string_lossy().to_string()]); } }
static EXTENSION_STATE_DIR: std::sync::RwLock<Option<PathBuf>> = std::sync::RwLock::new(None);

pub(crate) fn remember_extension_dir(dir: PathBuf) {
    if let Ok(mut current) = EXTENSION_STATE_DIR.write() { *current = Some(dir); }
}

/// The bound shared server's unpacked extension folder, if startup has established one.
fn platform_extensions_dir() -> Option<PathBuf> {
    let home = awui_core::platform::home_dir();
    let state = EXTENSION_STATE_DIR.read().ok().and_then(|current| current.clone())
        .or_else(|| std::env::var_os("AWUI_STATE_DIR").map(PathBuf::from))
        .unwrap_or_else(|| awui_core::platform::default_state_dir(&|key| std::env::var(key).ok(), &home));
    Some(state)
}



pub fn extension_file(name: &str) -> Option<PathBuf> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<(Option<PathBuf>,std::collections::HashMap<String,PathBuf>)>> = std::sync::OnceLock::new();
    let active = platform_extensions_dir();
    let found = CACHE.get_or_init(|| std::sync::Mutex::new((None, std::collections::HashMap::new())));
    if let Ok(mut cache) = found.lock() {
        let (root, found) = &mut *cache;
        if *root != active {
            *root = active;
            found.clear();
        }
        if let Some(file) = found.get(name) { return Some(file.clone()); }
        let path = find_extension_file(name);
        if let Some(file) = path.clone() { found.insert(name.to_string(),file); }
        path
    } else { None }
}

fn find_extension_file(name: &str) -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("AWUI_EXTENSIONS_DIR") {
        let file = PathBuf::from(dir).join(name);
        if file.is_file() { return Some(file) }
    }
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).map(Path::to_path_buf)?;
    for base in [platform_extensions_dir(),Some(workspace.join("extensions")),option_env!("AWUI_BUNDLED_EXTENSION_DIR").map(PathBuf::from)] {
        if let Some(file) = base.map(|dir| dir.join(name)).filter(|file| file.is_file()) { return Some(file) }
    }
    None
}

pub(crate) fn orchestration_instructions() -> String {
    "Call list_profiles before delegating. In omp, use eval to discover and call the registered tools. Pass the listed harness and model, or the profile id, to delegate_task. Use the registered awui tools directly, never shell commands or another CLI. For independent bounded work use delegate_task; use task_status, task_cancel, thread_send, thread_read and thread_wait to coordinate. Do not claim a delegated result before the tool supplies it.".to_string()
}

fn tool_credentials() -> (String,String) {
    let token = crate::chats::uuid_v4().replace('-',"") + &crate::chats::uuid_v4().replace('-',"");
    let url = std::env::var("AWUI_BASE_URL").unwrap_or_else(|_| "http://127.0.0.1:4783".to_string());
    (format!("{url}/api/render"),token)
}

impl PiAdapter {
    /// Only a missing isolated provider file is seeded, and only Pi's named proxy provider.
    fn mirror_litellm(&self, agent: &Path) -> Result<(),String> {
        let target = agent.join("models.json");
        if target.exists() { return Ok(()) }
        let Some(source) = std::env::var("HOME").ok().map(|home| PathBuf::from(home).join(".pi/agent/models.json")) else { return Ok(()) };
        let providers = std::fs::read_to_string(source).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).and_then(|value| value.get("providers").cloned()).unwrap_or_default();
        let Some(litellm) = providers.get("litellm").filter(|provider| provider.get("baseUrl").and_then(Value::as_str).is_some()) else { return Ok(()) };
        let tmp = target.with_extension("tmp");
        std::fs::create_dir_all(agent).map_err(|error| error.to_string())?;
        std::fs::write(&tmp,format!("{}\n",json!({"providers":{"litellm":litellm}}))).map_err(|error| error.to_string())?;
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&tmp,std::fs::Permissions::from_mode(0o600)).map_err(|error| error.to_string())?; }
        std::fs::rename(&tmp,&target).map_err(|error| error.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

    fn fixture(name:&str) -> String { std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures").join(name).to_string_lossy().to_string() }
    fn omp_adapter(scratch:&crate::testing::Scratch) -> PiAdapter {
        PiAdapter::with_launch("omp",Some(&awui_core::user_config::LaunchSetting {
            command:Some("node".to_string()),args:vec![fixture("fake-omp.mjs")],
            env:awui_core::user_config::EnvMap(vec![
                ("OMP_AGENT_DIR".to_string(),scratch.path.join("agent").to_string_lossy().to_string()),
                ("OMP_SESSION_DIR".to_string(),scratch.path.join("sessions").to_string_lossy().to_string()),
                ("FAKE_OMP_STATE".to_string(),scratch.path.join("state.json").to_string_lossy().to_string()),
            ]),
        }))
    }

    #[cfg(unix)]
    #[test]
    fn the_omp_lease_probe_is_read_only_and_foreign_sessions_are_a_lock() {
        let scratch=crate::testing::Scratch::new("omp-lease");
        let program=scratch.path.join("lease-probe.sh");
        let calls=scratch.path.join("calls");
        std::fs::write(&program,format!("#!/bin/sh\nprintf '%s\\n' \"$*\" > '{}'\nprintf '%s\\n' '{{\"held\":[\"other\",\"actual-lease\"]}}'\n",calls.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program,std::fs::Permissions::from_mode(0o700)).unwrap();
        let adapter=PiAdapter::with_parts("omp","omp",program.to_string_lossy().into_owned(),vec![],Default::default(),None);
        assert_eq!(adapter.held_elsewhere("actual-lease").unwrap(),true);
        let argv=std::fs::read_to_string(&calls).unwrap();
        assert!(argv.contains("session lease --json -- actual-lease"),"read-only arguments: {argv}");
        assert_eq!(adapter.held_elsewhere("not-held").unwrap(),false);
        let missing=PiAdapter::with_parts("omp","omp",scratch.path.join("missing-omp").to_string_lossy().into_owned(),vec![],Default::default(),None);
        assert!(missing.held_elsewhere("actual-lease").is_err(),"an unavailable probe is not ownership proof");
    }

    #[test]
    fn spawn_env_forwards_the_chats_render_catalogue_and_drops_inherited_tool_variables() {
        let scratch = crate::testing::Scratch::new("pi-tool-env");
        let adapter = PiAdapter::with_launch("pi", Some(&awui_core::user_config::LaunchSetting {
            command: Some("pi".into()),
            args: Vec::new(),
            env: awui_core::user_config::EnvMap(vec![
                ("AWUI_RENDER_TOOLS_FILE".into(), "/tmp/ambient/render.json".into()),
                ("AWUI_ORCH_TOOLS_FILE".into(), "/tmp/ambient/orch.json".into()),
                ("AWUI_RENDER_TOKEN".into(), "ambient".into()),
            ]),
        }));
        let tool_env = vec![
            ("AWUI_RENDER_URL".to_string(), "http://127.0.0.1:4783/api/render".to_string()),
            ("AWUI_RENDER_TOKEN".to_string(), "r0ken".to_string()),
            ("AWUI_RENDER_TOOLS_FILE".to_string(), "/tmp/chat/render/tools.json".to_string()),
            ("AWUI_ORCH_TOOLS_FILE".to_string(), "/tmp/chat/orch/tools.json".to_string()),
            ("NOT_A_TOOL".to_string(), "x".to_string()),
        ];
        let env = adapter.spawn_env(&scratch.path, &OpenChat { tool_env: Some(tool_env), ..Default::default() });
        let get = |name: &str| env.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone());
        assert_eq!(get("AWUI_RENDER_TOOLS_FILE").as_deref(), Some("/tmp/chat/render/tools.json"));
        assert_eq!(get("AWUI_RENDER_TOKEN").as_deref(), Some("r0ken"));
        assert_eq!(get("AWUI_RENDER_URL").as_deref(), Some("http://127.0.0.1:4783/api/render"));
        assert_eq!(get("AWUI_ORCH_TOOLS_FILE").as_deref(), Some("/tmp/chat/orch/tools.json"));
        assert_eq!(get("NOT_A_TOOL"), None);
    }

    #[test]
    fn bound_state_extensions_resolve_only_after_the_assets_arrive() {
        let scratch = crate::testing::Scratch::new("pi-extension-state");
        let file = scratch.path.join("extensions").join("awui-packaged-probe.ts");
        assert_eq!(extension_file("awui-packaged-probe.ts"), None, "a missing source is not a stale successful lookup");
        let adapter = PiAdapter::with_parts("pi", "Pi", "pi".into(), Vec::new(), Default::default(), None);
        adapter.bind_state_dir(&scratch.path);
        assert!(extension_file("awui-packaged-probe.ts").is_none(), "the state directory must not pretend to have the missing file");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "// packaged test extension\n").unwrap();
        assert_eq!(extension_file("awui-packaged-probe.ts"), Some(file));
    }

    #[test]
    fn read_only_and_awui_launch_arguments_cannot_be_loosened_by_configuration() {
        let scratch = crate::testing::Scratch::new("arguments");
        let config = awui_core::user_config::LaunchSetting { command:Some("node".to_string()),args:vec!["--tools".to_string(),"bash".to_string()],env:Default::default() };
        let adapter = PiAdapter::with_launch("omp",Some(&config));
        let args = adapter.spawn_args(&scratch.path,None,&OpenChat { read_only:true,..Default::default() });
        assert!(args.ends_with(&["--no-tools".to_string(),"--tools=read,grep,glob".to_string(),"--no-extensions".to_string(),"--approval-mode=always-ask".to_string(),"--cwd".to_string(),scratch.path.to_string_lossy().to_string()]));
        assert!(!args.contains(&"-e".to_string()));
        let awui = PiAdapter::awui(&scratch.path,Some("pi"));
        let mut awui_options = awui.open_options(&scratch.path);
        awui_options.tool_env = Some(Vec::new());
        let args = awui.spawn_args(&scratch.path,None,&awui_options);
        assert!(args.contains(&"--exclude-tools".to_string()));
        assert!(args.iter().any(|arg| arg.ends_with("render-html.ts")));
        assert!(args.iter().any(|arg| arg.ends_with("eval-python.ts")));
        assert!(args.iter().any(|arg| arg.ends_with("render-html.ts")));
        assert!(args.iter().any(|arg| arg.ends_with("eval-python.ts")));
        assert!(!args.iter().any(|arg| arg.ends_with("rewind-to.ts")));
    }

    #[test]
    fn an_omp_seed_records_the_portable_record_in_its_native_store() {
        let scratch=crate::testing::Scratch::new("seeded-omp");
        let adapter=omp_adapter(&scratch);
        let seed=crate::handoff::Seed{title:Some("Carry this".into()),turns:vec![crate::handoff::SeedTurn{prompt:"inspect the tree".into(),steps:vec![crate::handoff::SeedStep::Text{text:"inspected".into(),thinking:String::new()}],..Default::default()}],count:1,..Default::default()};
        let id=adapter.seed_session(&scratch.path,&seed).unwrap_or_else(|error|panic!("omp did not accept the native seed: {error}"));
        let native=crate::pi_sessions::session_file(&adapter.session_root().unwrap(),&id).expect("omp indexes its per-project seed");
        let history=adapter.history(&scratch.path,&id);let text=serde_json::to_string(&history).unwrap_or_default();
        assert!(text.contains("inspect the tree")&&text.contains("inspected"),"native seed {history:?} from {}",native.display());
        #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;assert_eq!(std::fs::metadata(native).unwrap().permissions().mode()&0o777,0o600);}

    }

    #[test]
    fn pi_writes_a_seed_as_a_private_new_session_and_reads_it_whole() {
        let scratch=crate::testing::Scratch::new("seeded-pi");
        let adapter=PiAdapter::with_launch("pi",Some(&awui_core::user_config::LaunchSetting{command:Some("node".into()),args:vec![fixture("fake-omp.mjs")],env:awui_core::user_config::EnvMap(vec![("PI_CODING_AGENT_DIR".into(),scratch.path.join("agent").to_string_lossy().to_string())])}));
        let seed=crate::handoff::Seed{title:Some("Read me".into()),turns:vec![crate::handoff::SeedTurn{prompt:"native".into(),steps:vec![crate::handoff::SeedStep::Text{text:"carried".into(),thinking:String::new()}],..Default::default()}],count:1,..Default::default()};
        let id=adapter.seed_session(&scratch.path,&seed).unwrap();
        let native=crate::pi_sessions::session_file(&adapter.session_root().unwrap(),&id).expect("seed is indexed");
        assert!(adapter.history(&scratch.path,&id).iter().any(|item|item["text"]=="carried"));
        #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;assert_eq!(std::fs::metadata(native).unwrap().permissions().mode()&0o777,0o600);        }
    }

    #[test]
    fn a_running_or_disposed_pi_child_never_reports_an_unexpected_stop() {
        let scratch = crate::testing::Scratch::new("pi-stop");
        let env = vec![("PATH".to_string(), std::env::var("PATH").unwrap_or_default())];
        // The child says it started, then stays alive: the reader is provably running while
        // the child is, without a sleep standing in for the thread's start.
        let (rpc, stdout) = PiRpc::spawn("sh", &["-c".to_string(), "printf '%s\\n' '{\"type\":\"agent_start\"}'; sleep 60".to_string()], &scratch.path, &env).unwrap();
        let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let adapter = PiAdapter::with_parts("pi", "Pi", "sh".into(), vec![], Default::default(), None);
        adapter.spawn_reader(&rpc, stdout, &Arc::new(Mutex::new(crate::pi_events::PiFold::default())), events);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let started = loop {
            match rx.try_recv() {
                Ok(event) => break event,
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(5)),
                Err(error) => panic!("a running child is not a stop: {error:?}"),
            }
        };
        assert!(matches!(started, HarnessEvent::Busy), "the reader reports the child's start, not a stop: {started:?}");
        rpc.kill();
        // The reader ends when the killed child's pipe closes; waiting for that end proves
        // it ran the dispose guard, instead of asserting before the guard could report.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            match rx.try_recv() {
                Ok(event) => panic!("a disposed chat is not an unexpected stop: {event:?}"),
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => break,
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(5)),
                Err(error) => panic!("the reader did not finish after the kill: {error:?}"),
            }
        }
    }

    #[test]
    fn a_pi_child_that_ends_on_its_own_names_its_exit_status() {
        let scratch = crate::testing::Scratch::new("pi-exit");
        let env = vec![("PATH".to_string(), std::env::var("PATH").unwrap_or_default())];
        let (rpc, stdout) = PiRpc::spawn("sh", &["-c".to_string(), "echo 'no such model' >&2; exit 7".to_string()], &scratch.path, &env).unwrap();
        let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let adapter = PiAdapter::with_parts("pi", "Pi", "sh".into(), vec![], Default::default(), None);
        adapter.spawn_reader(&rpc, stdout, &Arc::new(Mutex::new(crate::pi_events::PiFold::default())), events);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let event = loop {
            match rx.try_recv() {
                Ok(event) => break event,
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(10)),
                Err(error) => panic!("the child's end is not reported: {error:?}"),
            }
        };
        match event {
            HarnessEvent::Fatal { message } => assert_eq!(message, "pi stopped unexpectedly (exit status 7: no such model)"),
            other => panic!("expected a fatal stop, got {other:?}"),
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn pi_and_omp_keep_inline_images_on_all_three_message_paths() {
        for base in ["pi","omp"] {
            let scratch = crate::testing::Scratch::new(&format!("{base}-images"));
            let state = scratch.path.join("commands.jsonl");
            let args = vec![fixture(if base == "omp" { "fake-omp.mjs" } else { "fake-pi.mjs" }),"--mode".into(),if base == "omp" { "rpc-ui".into() } else { "rpc".into() }];
            let env = vec![("PATH".into(),std::env::var("PATH").unwrap()),(if base == "omp" { "FAKE_OMP_STATE".into() } else { "FAKE_PI_STATE".into() },state.to_string_lossy().to_string())];
            let (rpc,stdout) = PiRpc::spawn("node",&args,&scratch.path,&env).unwrap();
            let (events,_rx) = tokio::sync::mpsc::unbounded_channel();
            let answers = Arc::clone(&rpc.answers);
            let omp = base == "omp";
            let reader_events = events.clone();
            std::thread::spawn(move||crate::pi_rpc::read_records(stdout,answers,omp,|_|Vec::new(),reader_events));
            let chat = PiChat { rpc,fold:Arc::new(Mutex::new(crate::pi_events::PiFold::default())),omp,sessions:None,events,ready:Arc::new((Mutex::new(false),std::sync::Condvar::new())) };
            let image = json!({"type":"image","data":PNG,"mimeType":"image/png"});
            chat.fold.lock().unwrap().state = Some(json!({"isStreaming":true}));
            assert!(!chat.state_is_running(), "{base}: a state left from the last run does not make an idle harness busy");
            chat.prompt_with_images("prompt".into(),None,vec![image.clone()]);
            assert!(chat.steer_with_images("steer".into(),vec![image.clone()]));
            assert!(chat.follow_up_with_images("follow_up".into(),vec![image.clone()]));
            chat.dispose();
            drop(chat);
            if base == "omp" {
                let state: Value = serde_json::from_str(&std::fs::read_to_string(state).unwrap()).unwrap();
                let sent = state["imageCommands"].as_array().unwrap();
                assert_eq!(sent.len(),3);
                assert_eq!(sent.iter().map(|command|command["type"].as_str()).collect::<Vec<_>>(),vec![Some("prompt"),Some("steer"),Some("follow_up")]);
                assert!(sent.iter().all(|command|command["images"]==json!([image])));
            } else {
                let commands = std::fs::read_to_string(state).unwrap().lines().filter_map(|line|serde_json::from_str::<Value>(line).ok().and_then(|row|row.get("commands").cloned())).filter(|command|matches!(command["type"].as_str(),Some("prompt"|"steer"|"follow_up"))).collect::<Vec<_>>();
                assert_eq!(commands.len(),3);
                assert_eq!(commands.iter().map(|command|command["type"].as_str()).collect::<Vec<_>>(),vec![Some("prompt"),Some("prompt"),Some("follow_up")]);
                assert_eq!(commands[1]["streamingBehavior"], "steer");
                assert!(commands.iter().all(|command|command["images"]==json!([image])));
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stop_ends_the_agents_omp_leaves_working_and_their_rows_with_them() {
        let scratch = crate::testing::Scratch::new("omp-lingering");
        let state = scratch.path.join("state.json");
        let config = awui_core::user_config::LaunchSetting { command: Some("node".into()), args: vec![fixture("fake-omp.mjs")], env: awui_core::user_config::EnvMap(vec![
            ("PI_CODING_AGENT_DIR".into(), scratch.path.join("agent").to_string_lossy().into_owned()),
            ("FAKE_OMP_STATE".into(), state.to_string_lossy().into_owned()),
        ]) };
        let folder = awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: scratch.path.to_string_lossy().into_owned(), name: "scratch".into(), direnv: None };
        let chat = crate::chats::Chats::new().create_bare(&PiAdapter::with_launch("omp", Some(&config)), folder, false);
        let tool = || chat.items().into_iter().find(|item| item["kind"] == "tool").unwrap_or_default();
        chat.send("lingering");
        crate::testing::until("the agent", || tool()["jobs"][0]["status"] == "running").await;
        assert_eq!(tool()["subagents"]["runs"][0]["status"], "running");
        chat.abort_and_wait().await;
        assert_eq!((&tool()["jobs"][0]["status"], &tool()["subagents"]["runs"][0]["status"]), (&json!("stopped"), &json!("stopped")));
        crate::testing::until("omp's own cancel", || std::fs::read_to_string(&state).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).is_some_and(|state| state["cancelledAgents"] == json!(["Ticker"]))).await;
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_replaced_message_keeps_its_picture_and_a_refused_one_keeps_the_chat() {
        let scratch = crate::testing::Scratch::new("omp-rewind-image");
        let state = scratch.path.join("state.json");
        let open = |id: &str, file: &str| {
            let config = awui_core::user_config::LaunchSetting { command: Some("node".into()), args: vec![fixture(file)], env: awui_core::user_config::EnvMap(vec![
                ("PI_CODING_AGENT_DIR".into(), scratch.path.join("agent").to_string_lossy().into_owned()),
                ("FAKE_OMP_STATE".into(), state.to_string_lossy().into_owned()),
            ]) };
            let folder = awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: scratch.path.to_string_lossy().into_owned(), name: "scratch".into(), direnv: None };
            crate::chats::Chats::new().create_bare(&PiAdapter::with_launch(id, Some(&config)), folder, false)
        };
        let idle = |chat: Arc<crate::chats::Chat>, prompts: usize| async move {
            tokio::time::timeout(std::time::Duration::from_secs(20), async {
                while chat.status() != crate::chats::Status::Idle || chat.items().iter().filter(|item| item["kind"] == "assistant").count() < prompts { tokio::time::sleep(std::time::Duration::from_millis(20)).await }
            }).await.unwrap_or_else(|_| panic!("the turn did not settle: {:?}", chat.items()));
        };
        let stored = awui_core::image_store::remember_image("image/png", PNG).unwrap();
        let chat = open("omp", "fake-omp.mjs");
        chat.send("one"); idle(chat.clone(), 1).await;
        chat.send("two"); idle(chat.clone(), 2).await;
        chat.rewind(2, "two again", vec![stored.clone()]).await.expect("replaced");
        idle(chat.clone(), 2).await;
        let users = chat.items().into_iter().filter(|item| item["kind"] == "user").collect::<Vec<_>>();
        assert_eq!(users.iter().map(|item| item["text"].as_str().unwrap()).collect::<Vec<_>>(), ["one", "two again"], "sent once");
        // The branch a rewind starts names the model it runs on, or the next open loses it.
        let saved = serde_json::from_str::<Value>(&std::fs::read_to_string(&state).unwrap()).unwrap();
        assert_eq!(saved["sessions"][chat.session_id().unwrap().trim_start_matches("omp:")]["modelChanges"], json!([{"model":"fakeomp/m1","prompts":1}]));
        assert_eq!((&users[1]["imageCount"], &users[1]["images"]), (&json!(1), &json!([stored])));
        chat.dispose("done");
        // This stand-in offers no /rewind-to: nothing may be lost from the page.
        let chat = open("pi", "fake-pi.mjs");
        chat.send("one"); idle(chat.clone(), 1).await;
        let before = chat.items();
        assert_eq!(chat.rewind(1, "changed", vec![stored]).await, Err((422, "rewind_failed")));
        assert_eq!(chat.status(), crate::chats::Status::Idle);
        let after = chat.items();
        assert_eq!(after[..before.len()], before[..]);
        assert!(after.last().unwrap()["text"].as_str().unwrap().contains("Could not replace"), "{after:?}");
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pi_steer_that_reaches_an_idle_harness_starts_one_turn() {
        let scratch = crate::testing::Scratch::new("pi-late-steer");
        let commands = scratch.path.join("commands.jsonl");
        let config = awui_core::user_config::LaunchSetting {
            command: Some("node".into()),
            args: vec![fixture("fake-pi.mjs")],
            env: awui_core::user_config::EnvMap(vec![
                ("PI_CODING_AGENT_DIR".into(), scratch.path.join("agent").to_string_lossy().into_owned()),
                ("FAKE_PI_STATE".into(), commands.to_string_lossy().into_owned()),
            ]),
        };
        let adapter = PiAdapter::with_launch("pi", Some(&config));
        let chats = crate::chats::Chats::new();
        let chat = chats.create_bare(&adapter, awui_core::workspaces::WorkspaceInfo {
            id: "w".into(), path: scratch.path.to_string_lossy().into_owned(), name: "scratch".into(), direnv: None,
        }, false);
        chat.send("finish before steer");
        assert!(chat.send_mode("/fixture-action", "steer").await.is_err());
        let image = json!({"type": "image", "data": PNG, "mimeType": "image/png"});
        chat.send_mode_with_images("slow correction", "steer", vec![image]).await.unwrap();
        let delivered = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                let snapshot = chat.snapshot();
                let prompts: Vec<_> = snapshot["items"].as_array().unwrap().iter()
                    .filter(|item| item["kind"] == "user" && item["text"] == "slow correction").collect();
                if snapshot["status"] == "running" && prompts.iter().any(|item| item["images"].is_array()) {
                    assert_eq!(prompts.len(), 1);
                    assert_eq!(prompts[0]["imageCount"], 1);
                    assert!(prompts[0].get("interjected").is_none());
                    assert_eq!(snapshot["queue"]["steering"], json!([]));
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        }).await;
        assert!(delivered.is_ok(), "Pi did not start a turn for the late steer: {}\n{}", chat.snapshot(), std::fs::read_to_string(commands).unwrap_or_default());
        chat.dispose("test");
    }

    /// A command an extension runs in place starts no agent run, so nothing else would end the turn.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_command_pi_handled_itself_leaves_the_chat_idle() {
        let scratch = crate::testing::Scratch::new("pi-handled");
        let adapter = PiAdapter::with_launch("pi", Some(&awui_core::user_config::LaunchSetting {
            command: Some("node".into()),
            args: vec![fixture("fake-pi.mjs")],
            env: awui_core::user_config::EnvMap(vec![("PI_CODING_AGENT_DIR".into(), scratch.path.join("agent").to_string_lossy().into_owned())]),
        }));
        let chat = crate::chats::Chats::new().create_bare(&adapter, awui_core::workspaces::WorkspaceInfo {
            id: "w".into(), path: scratch.path.to_string_lossy().into_owned(), name: "scratch".into(), direnv: None,
        }, false);
        chat.send("/fixture-action");
        let idle = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while chat.status() != crate::chats::Status::Idle { tokio::time::sleep(std::time::Duration::from_millis(10)).await; }
        }).await;
        assert!(idle.is_ok(), "{}", chat.snapshot());
        chat.dispose("test");
    }

    /// Pi's figure is in `get_session_stats`; read from `get_state` it was never there, and no ring drew.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pi_chat_reports_how_full_its_context_is() {
        let scratch = crate::testing::Scratch::new("pi-context");
        let adapter = PiAdapter::with_launch("pi", Some(&awui_core::user_config::LaunchSetting {
            command: Some("node".into()),
            args: vec![fixture("fake-pi.mjs")],
            env: awui_core::user_config::EnvMap(vec![("PI_CODING_AGENT_DIR".into(), scratch.path.join("agent").to_string_lossy().into_owned())]),
        }));
        let chat = crate::chats::Chats::new().create_bare(&adapter, awui_core::workspaces::WorkspaceInfo {
            id: "w".into(), path: scratch.path.to_string_lossy().into_owned(), name: "scratch".into(), direnv: None,
        }, false);
        let context = &chat.snapshot()["context"];
        assert_eq!((&context["tokens"], &context["window"], &context["percent"]), (&json!(50_000), &json!(200_000), &json!(25.0)), "{context}");
        chat.dispose("test");
    }

    #[test]
    fn prompt_image_fields_preserve_the_ref_shape_and_omit_empty_inputs() {
        let images = vec![json!({"type":"image","data":"first","mimeType":"image/png"}),json!({"type":"image","data":"second","mimeType":"image/png"})];
        assert_eq!(prompt_fields("look".into(),&images,|_|None).unwrap(),json!({"message":"look","images":images}));
        assert!(prompt_fields("stored".into(),&[json!({"id":"missing","mimeType":"image/png"})],|_|None).is_err());
        // A stored reference, as the send route passes it, inlines the stored bytes.
        let stored = |_: &str| Some(awui_core::image_store::StoredImage { mime_type: "image/png".into(), bytes: vec![1,2,3] });
        assert_eq!(prompt_fields("ref".into(),&[json!({"id":"abc","mimeType":"image/png"})],stored).unwrap()["images"],json!([{"type":"image","data":"AQID","mimeType":"image/png"}]));
        assert_eq!(prompt_fields("plain".into(),&[],|_|None).unwrap(),json!({"message":"plain"}));
        let echoed = json!({"type":"message_start","message":{"role":"user","content":[{"type":"image","data":"aGVsbG8gdG8gaGVyZQ==","mimeType":"image/png"},{"type":"image","data":"stored-picture","mimeType":"image/png"},{"type":"image","data":"","mimeType":"image/png"},{"type":"text","text":"prompt"}]}});
        let mut fold = crate::pi_events::PiFold::default();
        let events = fold.record(&echoed,false);
        let HarnessEvent::UserMessage { image_count,images,.. } = &events[0] else { panic!("user echo") };
        assert_eq!(*image_count,Some(3));
        assert_eq!(images.len(),2);
        assert_eq!(images[0]["id"],awui_core::image_store::image_refs(Some(&echoed["message"]["content"]))[0]["id"]);
        assert_eq!(images[1]["id"],"stored-picture","an unknown block is kept as an id, not claimed as bytes");
        assert!(images.iter().all(|image|image.get("data").is_none()&&image.get("id").is_some()));
    }
    #[test]
    fn omp_session_buckets_follow_pi_and_windows_project_path_syntax() {
        assert_eq!(crate::pi_sessions::sessions_dir_name("C:\\work\\awui"), "--C--work-awui--");
        assert_eq!(crate::launch::session_dir(Path::new("C:\\work\\awui"),None).unwrap(),PathBuf::from("--C--work-awui--"));
        assert_eq!(crate::launch::session_dir(Path::new("/work/awui"),None).unwrap(),PathBuf::from("--work-awui--"));
        assert_eq!(crate::launch::session_dir(Path::new("work/awui"),None).unwrap(),PathBuf::from("--work-awui--"));
    }

    #[test]
    fn native_usage_reads_compacted_default_stores_and_custom_stores_without_spawning() {
        for base in ["pi","omp"] {
            let scratch = crate::testing::Scratch::new(&format!("native-usage-{base}"));
            let agent = scratch.path.join("agent");
            let bucket = crate::launch::session_dir(&scratch.path,Some(&agent.to_string_lossy())).unwrap();
            let (root,override_dir,environ) = if base == "omp" {
                let sessions = scratch.path.join("custom-sessions");
                (sessions.clone(),None,vec![("OMP_AGENT_DIR".into(),agent.to_string_lossy().to_string()),("OMP_SESSION_DIR".into(),sessions.to_string_lossy().to_string())])
            } else {
                (agent.join("sessions"),Some(agent.join("flat-sessions")),vec![("PI_CODING_AGENT_DIR".into(),agent.to_string_lossy().to_string())])
            };
            let bucket = if base == "omp" { root.clone() } else { bucket };
            std::fs::create_dir_all(&bucket).unwrap();
            let file = bucket.join("2026-12-06T10-00-00-000Z_native.jsonl");
            std::fs::write(&file,[
                serde_json::json!({"type":"session","id":"native","cwd":scratch.path}).to_string(),
                serde_json::json!({"type":"message","id":"u","parentId":null,"timestamp":"2026-12-06T10-00:01.000Z","message":{"role":"user","content":"do not expose this prompt or its image bytes"}}).to_string(),
                serde_json::json!({"type":"message","id":"priced","parentId":"u","timestamp":"2026-12-06T10:00:02.000Z","message":{"role":"assistant","content":"ok","model":"priced-model","timestamp":100,"usage":{"input":20,"cacheRead":4,"cacheWrite":2,"output":8,"cost":{"total":0.01}}}}).to_string(),
                serde_json::json!({"type":"message","id":"unpriced","parentId":"priced","timestamp":"2026-12-06T10:00:03.000Z","message":{"role":"assistant","content":"also ok","model":"unpriced-model","usage":{"input":5,"output":2,"cost":{"total":0}}}}).to_string(),
                serde_json::json!({"type":"message","id":"handoff","parentId":"unpriced","timestamp":"2026-12-06T10:00:04.000Z","message":{"role":"assistant","model":"handoff","usage":{"input":0,"cacheRead":0,"cacheWrite":0,"output":0,"cost":{"total":0}}}}).to_string(),
                serde_json::json!({"type":"message","id":"result","parentId":"handoff","timestamp":"2026-12-06T10:00:05.000Z","message":{"role":"toolResult","content":"no model call","usage":{"input":0}}}).to_string(),
            ].join("\n")).unwrap();
            let before = std::fs::read(&file).unwrap();
            let adapter = PiAdapter::with_launch(base,Some(&awui_core::user_config::LaunchSetting {
                // A mistaken model probe or session open fails this test.
                command:Some("/this/harness/must/not/spawn".into()),args:Vec::new(),env:awui_core::user_config::EnvMap(environ.clone()),
            }));
            if base == "omp" {
                let nested = root.join("project").join("2026-12-06T10-00-00-000Z_nested.jsonl");
                std::fs::create_dir_all(nested.parent().unwrap()).unwrap();
                std::fs::copy(&file,&nested).unwrap();
                assert_eq!(adapter.native_usage(&scratch.path,"nested").len(),2,"omp also scans one project bucket below its store");
            }
            let rows = adapter.recent_sessions(std::slice::from_ref(&scratch.path),10);
            assert_eq!(rows.len(),if base == "omp" { 2 } else { 1 },"{base} lists its native sessions without a model or ACP probe");
            assert_eq!(rows[0].native_id,"native");
            let usage = adapter.native_usage(&scratch.path,"native");
            assert_eq!(usage.len(),2,"{base} counts calls on every branch but excludes handoffs");
            assert_eq!(usage[0].at,100);
            assert_eq!(usage[0].model.as_deref(),Some("priced-model"));
            assert_eq!(usage[0].input,20);
            assert_eq!(usage[0].cached_input,4);
            assert_eq!(usage[0].cache_write,2);
            assert_eq!(usage[0].output,8);
            assert_eq!(usage[0].cost,Some(0.01));
            assert_eq!(usage[1].at,1_796_551_203_000);
            assert_eq!(usage[1].cost,None,"zero is unknown, not a claimed free call");
            assert_eq!(std::fs::read(&file).unwrap(),before,"the native session is read-only");
            assert!(adapter.native_usage(Path::new("/another/project"),"native").is_empty());
            assert!(adapter.native_usage(&scratch.path,"missing").is_empty());
            assert!(adapter.native_usage(&scratch.path,"agent").is_empty(),"a nested subagent artifact is not a parent session");

            if let Some(flat) = override_dir {
                let flat_file = flat.join(file.file_name().unwrap());
                std::fs::create_dir_all(&flat).unwrap();
                std::fs::copy(&file,&flat_file).unwrap();
                let env = awui_core::user_config::EnvMap(vec![("PI_CODING_AGENT_SESSION_DIR".into(),flat.to_string_lossy().to_string())]);
                let override_adapter = PiAdapter::with_launch(base,Some(&awui_core::user_config::LaunchSetting { command:None,args:Vec::new(),env }));
                assert!(!override_adapter.history(&scratch.path,"native").is_empty(),"a flat Pi override restores its history");
                let flat_usage = override_adapter.native_usage(&scratch.path,"native");
                assert_eq!(flat_usage.len(),2,"a flat Pi override wins even when the default bucket exists: {flat_usage:?}");
            }
        }
    }

    #[test]
    fn an_edited_session_file_is_read_again_and_a_vanished_index_entry_walks_the_store() {
        let scratch = crate::testing::Scratch::new("pi-re-read");
        let adapter = PiAdapter::with_launch("pi", Some(&awui_core::user_config::LaunchSetting {
            command: None,
            args: Vec::new(),
            env: awui_core::user_config::EnvMap(vec![("PI_CODING_AGENT_DIR".into(), scratch.path.join("agent").to_string_lossy().to_string())]),
        }));
        let bucket = scratch.path.join("agent/sessions/--project--");
        std::fs::create_dir_all(&bucket).unwrap();
        let file = bucket.join("2026-12-06T10-00-00-000Z_native-edit.jsonl");
        let write = |text: &str| std::fs::write(&file, [
            json!({"type":"session","id":"native-edit","cwd":"/project","timestamp":"2026-12-06T10:00:00.000Z"}).to_string(),
            json!({"type":"message","id":"u","parentId":null,"timestamp":"2026-12-06T10:00:01.000Z","message":{"role":"user","content":text}}).to_string(),
            json!({"type":"message","id":"a","parentId":"u","timestamp":"2026-12-06T10:00:02.000Z","message":{"role":"assistant","content":"ok"}}).to_string(),
        ].join("
")).unwrap();
        write("first prompt");
        let first = adapter.history(Path::new("/project"), "native-edit");
        assert_eq!(first[0]["text"], "first prompt");
        assert_eq!(adapter.native_usage(Path::new("/project"), "native-edit").len(), 0);
        // A grown/edited file misses both the transcript and the usage cache: same stamp differs.
        write("first prompt has become longer text");
        let edited = adapter.history(Path::new("/project"), "native-edit");
        assert_eq!(edited[0]["text"], "first prompt has become longer text", "an edited session file is read again");
        // The path index is checked for existence: deleting the file does not keep a stale hit.
        std::fs::remove_file(&file).unwrap();
        assert!(adapter.history(Path::new("/project"), "native-edit").is_empty(), "a vanished file falls back to the walk and finds nothing");
        // Running the lookup twice on the same store must not repeat the walk; behaviour is the same answer.
        write("back again");
        assert_eq!(adapter.history(Path::new("/project"), "native-edit")[0]["text"], "back again");
    }

    #[test]
    fn omp_resumes_a_session_by_its_file_whatever_its_folder_is_called() {
        let scratch = crate::testing::Scratch::new("omp-old-folder");
        let adapter = omp_adapter(&scratch);
        let bucket = scratch.path.join("sessions").join("-old-name");
        std::fs::create_dir_all(&bucket).unwrap();
        let file = bucket.join("2026-01-01T00-00-00-000Z_01a1b671-149f-7398-a649-fdbacb9eb515.jsonl");
        std::fs::write(&file,"{\"type\":\"session\",\"version\":3,\"id\":\"01a1b671-149f-7398-a649-fdbacb9eb515\",\"timestamp\":\"2026-01-01T00:00:00.000Z\",\"cwd\":\"/work\"}\n").unwrap();
        let resumed = |id: &str| { let args = adapter.spawn_args(&scratch.path,Some(id),&OpenChat::default()); args[args.iter().position(|arg| arg == "--resume").unwrap() + 1].clone() };
        assert_eq!(resumed("01a1b671-149f-7398-a649-fdbacb9eb515"),file.to_string_lossy());
        assert_eq!(resumed("not-on-disk"),"not-on-disk");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_whose_model_is_gone_opens_on_the_default_one() {
        for deferred in [false,true] {
            let scratch = crate::testing::Scratch::new("omp-gone-model");
            let adapter = omp_adapter(&scratch);
            let state = scratch.path.join("state.json");
            std::fs::write(&state,json!({"spawns":[],"sessions":{"s1":{"cwd":scratch.path,"title":"Old","messages":[],"goneModel":"opencode-go/retired-1"}}}).to_string()).unwrap();
            let (chat,mut frames) = adapter.open(Some("s1"),&scratch.path,OpenChat { deferred,..OpenChat::default() });
            let mut notices = Vec::new();
            tokio::time::timeout(std::time::Duration::from_secs(30),async {
                while let Some(frame) = frames.recv().await {
                    match frame {
                        HarnessEvent::Fatal { message } => panic!("{message}"),
                        HarnessEvent::Notice { text,.. } => { notices.push(text); break }
                        _ => {}
                    }
                }
                assert_eq!(notices,["This session's model (opencode-go/retired-1) is not available any more, so it opened on fakeomp/m1."]);
                assert_eq!(chat.native_id(),"s1");
                chat.prompt("hello again".to_string(),None);
                let mut said = String::new();
                while let Some(frame) = frames.recv().await {
                    if let HarnessEvent::Fatal { message } = &frame { panic!("{message}") }
                    if let HarnessEvent::AssistantEnd { text,.. } = &frame { said = text.clone(); }
                    if matches!(frame,HarnessEvent::Settled) && !said.is_empty() { break }
                }
                assert_eq!(said,"omp says hello again");
            }).await.expect("the session opened and answered");
            let spawns = serde_json::from_str::<Value>(&std::fs::read_to_string(&state).unwrap()).unwrap()["spawns"].as_array().unwrap().clone();
            let last = spawns.last().unwrap()["args"].as_array().unwrap().clone();
            assert_eq!(last[last.iter().position(|arg| arg == "--model").unwrap() + 1],"fakeomp/m1");
            // Written with the first message, not by being opened, and then the next open keeps it.
            let saved = serde_json::from_str::<Value>(&std::fs::read_to_string(&state).unwrap()).unwrap();
            assert_eq!(saved["sessions"]["s1"]["modelChanges"],json!([{"model":"fakeomp/m1","prompts":0}]));
            chat.dispose();
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn refreshing_the_models_reads_them_again_and_keeps_the_current_one() {
        let scratch = crate::testing::Scratch::new("omp-refresh");
        let adapter = omp_adapter(&scratch);
        let state = scratch.path.join("state.json");
        let write = |extra: Value| { let mut whole = json!({"spawns":[],"sessions":{"s1":{"cwd":scratch.path,"title":"Old","messages":[]}}}); whole.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone()); std::fs::write(&state,whole.to_string()).unwrap(); };
        write(json!({}));
        let (chat,mut frames) = adapter.open(Some("s1"),&scratch.path,OpenChat { deferred:true,..OpenChat::default() });
        // A reopened chat says its whole config by the time it is ready, never one with the models still missing.
        let mut said = Vec::new();
        tokio::time::timeout(std::time::Duration::from_secs(30),async {
            while let Some(frame) = frames.recv().await {
                match frame { HarnessEvent::Config { config } => said.push(config), HarnessEvent::Ready => break, HarnessEvent::Fatal { message } => panic!("{message}"), _ => {} }
            }
        }).await.unwrap();
        assert!(!said.is_empty() && said.iter().all(|config| config["models"].as_array().is_some_and(|models| models.len() == 2)),"{said:?}");
        write(json!({"addedModel":"back-again"}));
        assert!(chat.refresh_models());
        let config = chat.config().unwrap();
        let keys: Vec<&str> = config["models"].as_array().unwrap().iter().filter_map(|model| model["key"].as_str()).collect();
        assert_eq!(keys,["fakeomp/m1","fakeomp/org/m2","fakeomp/back-again"]);
        assert_eq!((config["model"].as_str(),config["thinkingLevels"].as_array().unwrap().len()),(Some("fakeomp/m1"),4));
        // A child that cannot answer leaves the list that was there.
        chat.dispose();
        assert!(!chat.refresh_models());
        assert_eq!(chat.config().unwrap()["models"].as_array().unwrap().len(),3);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_with_no_model_left_says_so() {
        let scratch = crate::testing::Scratch::new("omp-no-model");
        let adapter = omp_adapter(&scratch);
        std::fs::write(scratch.path.join("state.json"),json!({"spawns":[],"noModels":true,"sessions":{"s1":{"cwd":scratch.path,"title":"Old","messages":[],"goneModel":"opencode-go/retired-1"}}}).to_string()).unwrap();
        let (_chat,mut frames) = adapter.open(Some("s1"),&scratch.path,OpenChat::default());
        let fatal = tokio::time::timeout(std::time::Duration::from_secs(30),async {
            loop { if let Some(HarnessEvent::Fatal { message }) = frames.recv().await { return message } }
        }).await.unwrap();
        assert!(fatal.contains("(opencode-go/retired-1) is not available any more, and omp has no other model to use"),"{fatal}");
    }

    #[test]
    fn a_child_that_exits_fails_its_open_call_at_once() {
        let scratch = crate::testing::Scratch::new("omp-exits");
        let env = vec![("PATH".to_string(),std::env::var("PATH").unwrap())];
        let (rpc,stdout) = PiRpc::spawn("node",&["-e".to_string(),"process.stdin.once('data', () => process.exit(1))".to_string()],&scratch.path,&env).unwrap();
        let (events,_) = tokio::sync::mpsc::unbounded_channel();
        let answer_state = Arc::clone(&rpc.answers);
        std::thread::spawn(move || crate::pi_rpc::read_records(stdout,answer_state,true,|_|Vec::new(),events));
        let started = std::time::Instant::now();
        assert_eq!(rpc.call_timeout("get_state",serde_json::json!({}),std::time::Duration::from_secs(30)),Err("pi is not running".to_string()));
        assert!(started.elapsed() < std::time::Duration::from_secs(20),"it waited out the whole timeout");
        assert!(!rpc.is_closed(),"nobody closed it: the exit is still reported as unexpected");
        rpc.kill();
    }

    #[test]
    fn direct_rpc_startup_sends_answered_commands() {
        let scratch = crate::testing::Scratch::new("direct-omp");
        let _adapter = omp_adapter(&scratch);
        let env = vec![("PATH".to_string(),std::env::var("PATH").unwrap()),("FAKE_OMP_STATE".to_string(),scratch.path.join("state.json").to_string_lossy().to_string()),("OMP_AGENT_DIR".to_string(),scratch.path.join("agent").to_string_lossy().to_string())];
        let args = vec![fixture("fake-omp.mjs"),"--mode".to_string(),"rpc-ui".to_string(),"--cwd".to_string(),scratch.path.to_string_lossy().to_string()];
        let (rpc,stdout) = PiRpc::spawn("node",&args,&scratch.path,&env).unwrap();
        let (events,_) = tokio::sync::mpsc::unbounded_channel();
        let answer_state = Arc::clone(&rpc.answers);
        std::thread::spawn(move || crate::pi_rpc::read_records(stdout,answer_state,true,|_|Vec::new(),events));
        let answer = rpc.call_timeout("get_state",serde_json::json!({}),std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(answer["sessionId"].is_string(),true);
        rpc.kill();
    }

    #[tokio::test]
    async fn omp_carries_models_tools_forms_and_native_commands() {
        let scratch = crate::testing::Scratch::new("omp-protocol");
        let adapter = omp_adapter(&scratch);
        let (chat,mut frames) = adapter.open(None,&scratch.path,OpenChat::default());
        tokio::time::timeout(std::time::Duration::from_secs(45),async {
            let initial = loop {
                let Some(HarnessEvent::Config { config }) = frames.recv().await else { continue };
                if !config["models"].as_array().is_none_or(|models| models.is_empty()) { break config }
            };
            assert_eq!(initial["model"],"fakeomp/m1");
            assert_eq!(initial["models"][0]["key"],"fakeomp/m1");
            assert_eq!(initial["models"][0]["levels"],serde_json::json!(["low","high","max"]));
            assert!(!initial.to_string().contains("http://secret"));
            assert!(chat.set_config(&serde_json::json!({"model":"fakeomp/org/m2","thinkingLevel":"high"})));
            chat.prompt("run tool please".to_string(),None);
            let mut saw_tool = false;
            while let Some(frame) = frames.recv().await {
                if matches!(frame,HarnessEvent::ToolEnd { .. }) { saw_tool = true; }
                if matches!(frame,HarnessEvent::Settled) { break }
            }
            assert!(saw_tool);
            chat.prompt("ask then tool".to_string(),None);
            let mut answered = false;
            while let Some(frame) = frames.recv().await {
                if let HarnessEvent::Request(request) = &frame {
                    assert_eq!(request.kind,"select");
                    assert_eq!(request.options.as_deref(),Some(&["Approve".to_string(),"Deny".to_string()][..]));
                    answered = true;
                    chat.respond(&request.id,serde_json::json!({"kind":"select","value":"Approve"}));
                }
                if matches!(frame,HarnessEvent::Settled) { break }
            }
            assert!(answered);
            chat.prompt("form please".to_string(),None);
            while let Some(frame) = frames.recv().await {
                if let HarnessEvent::Request(request) = &frame {
                    let html = chat.form_html(&request.id).expect("form html stays in the adapter");
                    assert!(html.contains("type=\"checkbox\""));
                    assert!(!serde_json::to_string(&request).unwrap().contains("<form>"));
                    chat.respond(&request.id,serde_json::json!({"kind":"form","data":{"t1":["a"],"notes":"safe"}}));
                }
                if matches!(frame,HarnessEvent::Settled) { break }
            }
            assert!(chat.steer("queued".to_string()));
            assert!(chat.replace_queue(&["direct".to_string()],&["next".to_string()]));
            assert!(chat.compact(Some("be brief")));
            assert!(chat.rename("test session"));
            let todos = chat.todos();
            assert_eq!(todos[0].phase.as_deref(),Some("Plan"));
            assert_eq!(todos[0].status,"completed");
            chat.dispose();
        }).await.expect("omp fixture timed out");
        let state: Value = serde_json::from_str(&std::fs::read_to_string(scratch.path.join("state.json")).unwrap()).unwrap();
        assert_eq!(state["lastModel"],"fakeomp|org/m2");
    }
}
