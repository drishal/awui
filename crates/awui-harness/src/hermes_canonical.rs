//! The canonical session dialect (`src/server/harness/hermes-canonical.ts`): how a chat rides the
//! Hermes gateway that owns its home.
//!
//! A ticketed `/api/ws` connection speaks Hermes's canonical wire — the one its own Ink TUI,
//! Desktop, and dashboard use — where the session namespace has different verbs and stricter
//! contracts than the stdio `tui_gateway.entry` dialect the chat code was written against:
//! `session.create` takes a closed parameter set with a `request_id`, prompts are admitted with a
//! client-minted `input_id` and fenced by `execution_generation`, edits are revision-fenced
//! `session.mutate` operations, and approvals arrive as events rather than server→client requests.
//!
//! Rather than rewrite the chat for that wire (and again on the next one), this module translates:
//! it presents the stdio dialect's methods and shapes on top of the canonical connection, the way
//! upstream's own clients do. The wire's differences land here, negotiated through
//! `runtime.describe`, instead of breaking every call site.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Value, json};

use crate::hermes_gateway::{GatewayEndpoint, GatewayGrant, Link, RpcError, SocketLink};

fn str_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_string()
}
/// Every number on this wire is a revision, a generation or a row id. They stay integers: Hermes checks
/// the type, and a fence written back as `5.0` was refused with a bare `invalid_params`.
fn num_of(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    value.as_i64().or_else(|| value.as_f64().filter(|number| number.is_finite()).map(|number| number as i64))
}

/// What `runtime.describe` promised: the create contract this owner accepts.
#[derive(Default, Clone)]
struct Described {
    sources: Vec<String>,
    parameters: Vec<String>,
}

/// The live session this link holds: its subscription and the two fences edits are checked against.
#[derive(Clone)]
struct Tracked {
    session_id: String,
    /// The durable id a resume is addressed by (the session survives this link).
    stored_id: String,
    subscription_id: String,
    revision: i64,
    generation: i64,
}

/// A pending approval/clarify, keyed by the prompt id its `…respond` verb wants back.
#[derive(Clone)]
struct Control {
    approval: bool,
    session_id: String,
    generation: i64,
    prompt_id: String,
}

/// The snapshot's rows in the stdio dialect's shape (`role`/`text`/`name`/`content`/`args`).
///
/// The canonical wire returns two copies. `messages` are the stored rows (`content` holds the
/// text, tools are `tool_name`); `display_messages`, only when `display_projection` was asked,
/// are what the TUI renders (`text`, `name`, `args`, and no tool output). Using `messages` alone
/// drops every user prompt; using only `display_messages` drops what a tool returned. This keeps
/// the display rows and fills tool output from the stored ones.
fn project_snapshot(snapshot: &Value) -> Vec<Value> {
    let raw: Vec<&Value> = snapshot.get("messages").and_then(Value::as_array).into_iter().flatten().filter(|row| row.is_object()).collect();
    let display: Vec<&Value> = snapshot.get("display_messages").and_then(Value::as_array).into_iter().flatten().filter(|row| row.is_object()).collect();
    let mut by_call: HashMap<String, &Value> = HashMap::new();
    let mut by_row: HashMap<i64, &Value> = HashMap::new();
    for row in &raw {
        let call = str_of(row.get("tool_call_id"));
        if !call.is_empty() { by_call.insert(call, row); }
        if let Some(id) = num_of(row.get("row_id")) { by_row.insert(id, row); }
    }
    let source = if display.is_empty() { raw } else { display };
    source.into_iter().map(|row| {
        let call = str_of(row.get("tool_call_id"));
        let stored = by_call.get(&call).copied().or_else(|| num_of(row.get("row_id")).and_then(|id| by_row.get(&id).copied()));
        let mut out = row.as_object().cloned().unwrap_or_default();
        let text = str_of(row.get("text"));
        let content = row.get("content").cloned().or_else(|| stored.and_then(|stored| stored.get("content").cloned()));
        let text = if !text.is_empty() { text } else {
            match &content {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Array(parts)) => parts.iter().map(|part| part.as_str().map(str::to_string).unwrap_or_else(|| str_of(part.get("text")))).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            }
        };
        let name = [row.get("name"), stored.and_then(|s| s.get("name")), stored.and_then(|s| s.get("tool_name")), row.get("tool_name")]
            .into_iter().flatten().map(|value| str_of(Some(value))).find(|value| !value.is_empty()).unwrap_or_default();
        let reasoning = [row.get("reasoning"), stored.and_then(|s| s.get("reasoning"))].into_iter().flatten().map(|value| str_of(Some(value))).find(|value| !value.is_empty()).unwrap_or_default();
        let context = [row.get("context"), stored.and_then(|s| s.get("context"))].into_iter().flatten().map(|value| str_of(Some(value))).find(|value| !value.is_empty()).unwrap_or_default();
        let args = row.get("args").cloned().or_else(|| stored.and_then(|s| s.get("args")).cloned());
        if !text.is_empty() { out.insert("text".to_string(), json!(text)); }
        if !name.is_empty() { out.insert("name".to_string(), json!(name)); }
        if let Some(content) = content { out.insert("content".to_string(), content); }
        if let Some(args) = args { out.insert("args".to_string(), args); }
        if !reasoning.is_empty() { out.insert("reasoning".to_string(), json!(reasoning)); }
        if !context.is_empty() { out.insert("context".to_string(), json!(context)); }
        Value::Object(out)
    }).collect()
}

/// The most rows one transcript read asks for, and holds. A longer chat keeps its newest.
const TRANSCRIPT_PAGE: usize = 500;
const TRANSCRIPT_ROWS: usize = 4000;

/// The `approval` / `clarify` request frame the chat already understands, for one canonical prompt.
fn prompt_frame(approval: bool, prompt_id: &str, payload: &Value) -> Value {
    if approval {
        let mut params = payload.as_object().cloned().unwrap_or_default();
        params.insert("request_id".to_string(), json!(prompt_id));
        return json!({ "jsonrpc": "2.0", "id": prompt_id, "method": "approval", "params": params });
    }
    // One question per card, unless a submitter asked for the batch (clarify_batch).
    let batch: Vec<Value> = payload.get("questions").and_then(Value::as_array).into_iter().flatten().filter(|question| question.is_object()).map(|question| {
        json!({
            "qid": if str_of(question.get("qid")).is_empty() { prompt_id.to_string() } else { str_of(question.get("qid")) },
            "question": str_of(question.get("question")),
            "choices": question.get("choices").and_then(Value::as_array).cloned().unwrap_or_default(),
            "multi_select": question.get("multi_select").and_then(Value::as_bool) == Some(true),
        })
    }).collect();
    let single = json!({
        "qid": prompt_id,
        "question": str_of(payload.get("question")),
        "choices": payload.get("choices").and_then(Value::as_array).cloned().unwrap_or_default(),
        "multi_select": payload.get("multi_select").and_then(Value::as_bool) == Some(true),
    });
    let questions = if !batch.is_empty() { batch } else if str_of(payload.get("question")).is_empty() { Vec::new() } else { vec![single] };
    json!({ "jsonrpc": "2.0", "id": prompt_id, "method": "clarify", "params": { "questions": questions } })
}

/// One chat's connection to the owner: the stdio dialect in, the canonical wire out.
///
/// The socket's callbacks reach back into this link, so the link is built first from a weak
/// reference (`Arc::new_cyclic`) and its socket is set right after the dial succeeds.
pub struct CanonicalLink {
    socket: OnceLock<Arc<SocketLink>>,
    described: Mutex<Option<Described>>,
    session: Mutex<Option<Tracked>>,
    rows: Mutex<Option<Vec<Value>>>,
    info: Mutex<Value>,
    controls: Mutex<HashMap<String, Control>>,
    /// Owner events may precede the create/resume response that first identifies this session.
    early_fences: Mutex<Option<(String, String, i64, i64)>>,
    on_event: Arc<dyn Fn(Value) + Send + Sync>,
    on_request: Arc<dyn Fn(Value) + Send + Sync>,
    event_listener: Mutex<Option<Arc<dyn Fn(Value) + Send + Sync>>>,
    request_listener: Mutex<Option<Arc<dyn Fn(Value) + Send + Sync>>>,
}

impl CanonicalLink {
    /// The link with no socket yet: its two callbacks upgrade the weak reference once it is live.
    fn skeleton() -> Arc<CanonicalLink> {
        Arc::new_cyclic(|weak: &std::sync::Weak<CanonicalLink>| {
            let (event_weak, request_weak) = (weak.clone(), weak.clone());
            CanonicalLink {
                socket: OnceLock::new(),
                described: Mutex::new(None),
                session: Mutex::new(None),
                rows: Mutex::new(None),
                info: Mutex::new(json!({})),
                controls: Mutex::new(HashMap::new()),
                early_fences: Mutex::new(None),
                event_listener: Mutex::new(None),
                request_listener: Mutex::new(None),
                on_event: Arc::new(move |params| {
                    // Qualified: the field is the same name as the method, and field syntax would
                    // call this closure back into itself.
                    if let Some(link) = event_weak.upgrade() { CanonicalLink::on_event(&link, params) }
                }),
                on_request: Arc::new(move |frame| {
                    if let Some(link) = request_weak.upgrade() { CanonicalLink::on_request(&link, frame) }
                }),
            }
        })
    }

    /// The socket is set between the skeleton and the first call, so every read after open has it.
    fn wire(&self) -> &Arc<SocketLink> {
        self.socket.get().expect("a canonical link is only handed out with its socket")
    }

    /// Dial the owner's canonical socket and wrap it in this dialect.
    pub fn open(endpoint: &GatewayEndpoint, ticket: &str) -> Result<Arc<CanonicalLink>, String> {
        let link = CanonicalLink::skeleton();
        let socket = SocketLink::open(endpoint, ticket, Arc::clone(&link.on_event), Arc::clone(&link.on_request))?;
        let _ = link.socket.set(socket);
        Ok(link)
    }

    /// The same link, over a grant `hermes gateway attach --json` minted: the owner's URL and
    /// ticket as the command printed them, translated like any other canonical connection.
    pub fn open_grant(grant: &GatewayGrant) -> Result<Arc<CanonicalLink>, String> {
        let link = CanonicalLink::skeleton();
        let socket = SocketLink::open_grant(grant, Arc::clone(&link.on_event), Arc::clone(&link.on_request))?;
        let _ = link.socket.set(socket);
        Ok(link)
    }

    /// The snapshot's `info` as a value, with no poison panic.
    fn info_value(&self) -> Value {
        self.info.lock().map(|info| info.clone()).unwrap_or_else(|_| json!({}))
    }

    fn require(&self) -> Result<Tracked, RpcError> {
        self.session.lock().ok().and_then(|session| session.clone()).ok_or_else(|| RpcError::new("hermes has no session on this connection"))
    }

    /// `runtime.describe`, once per connection: the create contract this owner accepts.
    fn describe(&self) -> Result<Described, RpcError> {
        if let Ok(held) = self.described.lock()
            && let Some(described) = held.clone()
        {
            return Ok(described);
        }
        let result = self.wire().request("runtime.describe", json!({}))?;
        let descriptor = result.get("session_create").filter(|value| value.is_object()).cloned().unwrap_or(json!({}));
        let described = Described {
            sources: descriptor.get("sources").and_then(Value::as_array).into_iter().flatten().map(|value| str_of(Some(value))).collect(),
            parameters: descriptor.get("parameters").and_then(Value::as_array).into_iter().flatten().map(|value| str_of(Some(value))).collect(),
        };
        if let Ok(mut held) = self.described.lock() { *held = Some(described.clone()) }
        Ok(described)
    }

    fn create(&self, params: &Value) -> Result<Value, RpcError> {
        let described = self.describe()?;
        // The owner names the sources it runs; "gui" is this surface, and a policy naming none
        // gets its first allowed one rather than a refused create.
        let source = if described.sources.iter().any(|source| source == "gui") {
            "gui".to_string()
        } else {
            described.sources.first().cloned().unwrap_or_else(|| "cli".to_string())
        };
        let mut request = serde_json::Map::new();
        request.insert("request_id".to_string(), json!(crate::chats::uuid_v4()));
        request.insert("source".to_string(), json!(source));
        let cwd = str_of(params.get("cwd"));
        if !cwd.is_empty() && described.parameters.iter().any(|parameter| parameter == "cwd") { request.insert("cwd".to_string(), json!(cwd)); }
        let title = str_of(params.get("title"));
        if !title.is_empty() && described.parameters.iter().any(|parameter| parameter == "title") { request.insert("title".to_string(), json!(title)); }
        let snapshot = self.wire().request("session.create", Value::Object(request))?;
        self.adopt(snapshot)
    }

    fn resume(&self, session_id: &str) -> Result<Value, RpcError> {
        let snapshot = self.wire().request("session.resume", json!({ "session_id": session_id, "source": "webui", "display_projection": true }))?;
        self.adopt(snapshot)
    }

    /// `session.history` is the stdio dialect's read. On this wire it is `session.transcript`: Hermes's own
    /// display rows, what a compaction folded away included, read without attaching to the session.
    /// A gateway from before that method projects the rows it still holds on a resume.
    fn history(&self, session_id: &str) -> Result<Value, RpcError> {
        let held = self.session.lock().ok().and_then(|session| session.clone());
        let attached = held.is_some();
        let target = held.map(|session| session.stored_id.clone()).unwrap_or_else(|| session_id.to_string());
        match self.transcript(&target) {
            Ok((rows, partial)) => return Ok(json!({ "messages": rows, "partial": partial, "info": self.info_value() })),
            Err(error) if error.reason() == "unknown_method" || error.code == Some(-32601) || (attached && error.reason() == "not_found") => {}
            Err(error) => return Err(error),
        }
        self.resume(&target)?;
        Ok(json!({
            "messages": self.rows.lock().ok().and_then(|rows| rows.clone()).unwrap_or_default(),
            "info": self.info_value(),
        }))
    }

    /// `session.transcript`, newest page first and put back in reading order; true when older rows were left out.
    fn transcript(&self, session_id: &str) -> Result<(Vec<Value>, bool), RpcError> {
        let (mut pages, mut held): (Vec<Vec<Value>>, usize) = (Vec::new(), 0);
        let (mut cursor, mut resets) = (None::<String>, 0);
        loop {
            let mut params = json!({ "session_id": session_id, "order": "latest", "limit": TRANSCRIPT_PAGE });
            if let Some(cursor) = &cursor { params["cursor"] = json!(cursor) }
            let mut page = self.wire().request("session.transcript", params)?;
            // The conversation was rewritten under the cursor: this page starts the read over.
            if page.get("reset").and_then(Value::as_bool) == Some(true) {
                resets += 1;
                if resets > 3 { return Err(RpcError::new("the conversation kept changing while it was read")) }
                pages.clear();
                held = 0;
            }
            let rows = page.get_mut("rows").and_then(Value::as_array_mut).map(std::mem::take).unwrap_or_default();
            held += rows.len();
            pages.push(rows);
            cursor = page.get("next_cursor").and_then(Value::as_str).filter(|cursor| !cursor.is_empty()).map(str::to_string);
            if cursor.is_none() || held >= TRANSCRIPT_ROWS || pages.len() > TRANSCRIPT_ROWS { break }
        }
        Ok((pages.into_iter().rev().flatten().collect(), cursor.is_some()))
    }

    /// Take a canonical snapshot as the stdio create/resume answer, keeping its fences.
    fn adopt(&self, snapshot: Value) -> Result<Value, RpcError> {
        let session_id = str_of(snapshot.get("session_id"));
        let subscription_id = str_of(snapshot.get("subscription_id"));
        let stored_id = str_of(snapshot.get("stored_session_id"));
        let previous = self.session.lock().ok().and_then(|session| session.clone());
        let mut tracked = Tracked {
            session_id: session_id.clone(),
            stored_id: if stored_id.is_empty() { session_id.clone() } else { stored_id },
            subscription_id,
            revision: num_of(snapshot.get("revision")).unwrap_or(0),
            generation: num_of(snapshot.get("execution_generation")).unwrap_or(0),
        };
        // The owner can send running-execution events while adopting the new viewer. A
        // snapshot's older fences must never roll these newer values backwards.
        if let Ok(mut early) = self.early_fences.lock()
            && let Some((early_session, kind, revision, generation)) = early.take()
            && (early_session.is_empty() || early_session == tracked.session_id)
        {
            tracked.generation = tracked.generation.max(generation);
            if (kind == "session.info" || kind == "session.updated") && revision > tracked.revision { tracked.revision = revision }
        }
        if let Ok(mut held) = self.session.lock() { *held = Some(tracked.clone()) }
        if let Ok(mut rows) = self.rows.lock() { *rows = Some(project_snapshot(&snapshot)) }
        // A resume over a live session returns a new subscription. Detach names no end_reason:
        // that field closes the conversation.
        if let Some(previous) = &previous
            && !previous.subscription_id.is_empty()
            && (previous.session_id != tracked.session_id || previous.subscription_id != tracked.subscription_id)
        {
            let _ = self.wire().request("session.detach", json!({ "session_id": previous.session_id, "subscription_id": previous.subscription_id }));
        }
        let info = snapshot.get("info").filter(|value| value.is_object()).cloned().unwrap_or(json!({}));
        if let Ok(mut held) = self.info.lock() {
            let mut merged = info.as_object().cloned().unwrap_or_default();
            merged.insert("running".to_string(), json!(snapshot.get("running").and_then(Value::as_bool) == Some(true)));
            *held = Value::Object(merged);
        }
        let mut answer = json!({ "session_id": tracked.session_id, "stored_session_id": tracked.stored_id, "info": self.info_value() });
        if let Some(todos) = snapshot.get("todo_state").filter(|value| value.is_object()) { answer["todo_state"] = todos.clone() }
        Ok(answer)
    }

    /// `prompt.submit`, with the stdio dialect's edit-and-retry done the canonical way: a `rewind`
    /// mutation first, then an admitted submission with a client-minted input id.
    fn submit(&self, params: &Value) -> Result<Value, RpcError> {
        let session = self.require()?;
        let mut target = num_of(params.get("truncate_before_row_id"));
        if target.is_none() && params.get("truncate_before_user_ordinal").is_some() {
            // The stdio dialect cuts by turn number; the canonical wire rewinds to a row.
            let history = self.history(&session.session_id)?;
            let users: Vec<Value> = history.get("messages").and_then(Value::as_array).into_iter().flatten().filter(|row| row.get("role").and_then(Value::as_str) == Some("user")).cloned().collect();
            let ordinal = num_of(params.get("truncate_before_user_ordinal")).unwrap_or(0) as usize;
            target = users.get(ordinal).and_then(|row| num_of(row.get("row_id")));
            // Submitting without the cut would add a second prompt where one was to be replaced.
            if target.is_none() { return Err(RpcError::new("That message is no longer in the session")) }
        }
        if let Some(target) = target {
            // Reading the transcript attaches to nothing, so the fences the cut is checked against are asked for here.
            self.resume(&session.stored_id)?;
            self.mutate("rewind", &json!({ "target_message_id": target }), true)?;
        }
        // The receipt fences the queued prompt, which the owner may only later start.
        let receipt = self.wire().request("prompt.submit", json!({
            "session_id": session.session_id,
            "text": str_of(params.get("text")),
            "input_id": crate::chats::uuid_v4(),
            "queued": params.get("queued").and_then(Value::as_bool) != Some(false),
        }))?;
        if let Some(generation) = num_of(receipt.get("execution_generation"))
            && let Ok(mut held) = self.session.lock()
            && let Some(session) = held.as_mut()
        {
            session.generation = session.generation.max(generation);
        }
        Ok(receipt)
    }

    /// `config.set`'s model and reasoning keys are session mutations on this wire.
    fn set_config(&self, params: &Value) -> Result<Value, RpcError> {
        let key = str_of(params.get("key"));
        if key == "model" {
            // The picker's value is "model --provider provider" (see switch_target in the adapter).
            let value = str_of(params.get("value"));
            let mut parts = value.split_whitespace();
            let model = parts.next().unwrap_or_default().to_string();
            let rest: Vec<&str> = parts.collect();
            let provider = rest.iter().position(|part| *part == "--provider").and_then(|at| rest.get(at + 1)).map(|provider| provider.to_string());
            let confirm = str_of(params.get("confirm"));
            let mut payload = json!({ "model": model });
            if let Some(provider) = provider { payload["provider"] = json!(provider) }
            if !confirm.is_empty() { payload["confirm"] = json!(confirm) }
            return self.mutate("model", &payload, true);
        }
        if key == "reasoning" {
            return self.mutate("reasoning", &json!({ "effort": str_of(params.get("value")) }), true);
        }
        // `show_reasoning` stays this verb: the session's live-stream flag, not an effort.
        self.wire().request("config.set", params.clone())
    }

    /// One revision-fenced edit; `fenced` edits also carry the generation they expect. A value pick
    /// refused for a stale fence is tried once more at the fences the refusal names, as Hermes
    /// Desktop does: applying the same value again is harmless, unlike a compare-and-set.
    fn mutate(&self, operation: &str, payload: &Value, fenced: bool) -> Result<Value, RpcError> {
        match self.mutate_once(operation, payload, fenced) {
            Ok(value) => Ok(value),
            Err(error) => {
                if !(operation == "model" || operation == "reasoning") || !self.adopt_refused_fences(&error) { return Err(error) }
                self.mutate_once(operation, payload, fenced)
            }
        }
    }

    /// A fence refusal did not change the session, and names its current fences in the error's
    /// data: take them (never moving backwards). True when the next attempt has new fences.
    fn adopt_refused_fences(&self, error: &RpcError) -> bool {
        let reason = if error.reason().is_empty() { error.message.clone() } else { error.reason() };
        if reason != "revision_conflict" && reason != "stale_generation" { return false }
        let Ok(mut held) = self.session.lock() else { return false };
        let Some(session) = held.as_mut() else { return false };
        let mut moved = false;
        if let Some(revision) = num_of(error.data.get("revision"))
            && revision > session.revision
        {
            session.revision = revision;
            moved = true;
        }
        if let Some(generation) = num_of(error.data.get("execution_generation"))
            && generation > session.generation
        {
            session.generation = generation;
            moved = true;
        }
        moved
    }

    fn mutate_once(&self, operation: &str, payload: &Value, fenced: bool) -> Result<Value, RpcError> {
        let session = self.require()?;
        let mut request = json!({
            "session_id": session.session_id,
            "request_id": crate::chats::uuid_v4(),
            "expected_revision": session.revision,
            "operation": operation,
            "payload": payload,
        });
        if fenced { request["expected_generation"] = json!(session.generation) }
        let result = self.wire().request("session.mutate", request)?;
        if let Ok(mut held) = self.session.lock()
            && let Some(session) = held.as_mut()
        {
            if let Some(revision) = num_of(result.get("revision")) { session.revision = revision }
            if let Some(generation) = num_of(result.get("execution_generation")) { session.generation = generation }
        }
        Ok(result)
    }

    fn detach(&self, end_reason: Option<&str>) -> Result<Value, RpcError> {
        let session = self.session.lock().ok().and_then(|mut session| session.take());
        let Some(session) = session else { return Ok(json!({ "detached": false })) };
        if session.subscription_id.is_empty() { return Ok(json!({ "detached": false })) }
        let mut request = json!({ "session_id": session.session_id, "subscription_id": session.subscription_id });
        if let Some(reason) = end_reason { request["end_reason"] = json!(reason) }
        self.wire().request("session.detach", request)
    }

    // ---- translation: the wire's events and prompts into the chat's ------------------------------

    fn on_event(&self, params: Value) {
        let kind = str_of(params.get("type"));
        let payload = params.get("payload").filter(|value| value.is_object()).cloned().unwrap_or(json!({}));
        self.adopt_event_fences(&kind, &params, &payload);
        if kind == "approval.request" || kind == "clarify.request" {
            let prompt_id = str_of(payload.get("prompt_id"));
            if prompt_id.is_empty() { return }
            let held = self.session.lock().ok().and_then(|session| session.clone());
            let session_id = if str_of(params.get("session_id")).is_empty() { held.as_ref().map(|session| session.session_id.clone()).unwrap_or_default() } else { str_of(params.get("session_id")) };
            let generation = num_of(payload.get("execution_generation")).or_else(|| held.as_ref().map(|session| session.generation)).unwrap_or(0);
            if let Ok(mut controls) = self.controls.lock() {
                controls.insert(prompt_id.clone(), Control { approval: kind == "approval.request", session_id, generation, prompt_id: prompt_id.clone() });
            }
            (self.on_request)(prompt_frame(kind == "approval.request", &prompt_id, &payload));
            return;
        }
        if kind == "approval.settled" || kind == "clarify.settled" {
            // Another client answered (or the owner gave up on) a prompt this one still shows.
            let prompt_id = str_of(payload.get("prompt_id"));
            if !prompt_id.is_empty() { CanonicalLink::on_event(self, json!({ "type": "request.cancel", "payload": { "id": prompt_id } })); }
        }
        if let Some(listener) = self.event_listener.lock().ok().and_then(|listener| listener.clone()) { listener(params) }
    }

    /// A real server→client request (sudo, secret), passed through as the chat's own frame.
    fn on_request(&self, frame: Value) {
        if let Some(listener) = self.request_listener.lock().ok().and_then(|listener| listener.clone()) { listener(frame) }
    }

    /// Keep the fences an edit must present current from the stream, as Hermes Desktop's canonical
    /// client does: the owner bumps the generation when a queued prompt starts running, and
    /// stamps it on that execution's events; a commit by another viewer, or the owner's own
    /// auto-title, moves the revision and says so in `session.info` / `session.updated`.
    fn adopt_event_fences(&self, kind: &str, params: &Value, payload: &Value) {
        let generation = num_of(params.get("execution_generation")).or_else(|| num_of(payload.get("execution_generation")));
        let payload_revision = num_of(payload.get("revision"));
        let Ok(mut held) = self.session.lock() else { return };
        let Some(session) = held.as_mut() else {
            if let Ok(mut early) = self.early_fences.lock() {
                let (session_id, _, revision, generation_so_far) = early.clone().unwrap_or_default();
                *early = Some((
                    session_id,
                    kind.to_string(),
                    revision.max(payload_revision.unwrap_or(0)),
                    generation_so_far.max(generation.unwrap_or(0)),
                ));
            }
            return;
        };
        let sid = str_of(params.get("session_id"));
        if !sid.is_empty() && sid != session.session_id { return }
        if let Some(generation) = generation
            && generation > session.generation
        {
            session.generation = generation;
        }
        let Some(revision) = payload_revision else { return };
        if kind == "session.info" || (kind == "session.updated" && revision > session.revision) { session.revision = session.revision.max(revision) }
    }
}

impl Link for CanonicalLink {
    fn attached(&self) -> bool { true }
    fn listen(&self, events: Arc<dyn Fn(Value) + Send + Sync>, requests: Arc<dyn Fn(Value) + Send + Sync>) {
        if let Ok(mut listener) = self.event_listener.lock() { *listener = Some(events) }
        if let Ok(mut listener) = self.request_listener.lock() { *listener = Some(requests) }
    }
    fn exited(&self) -> bool { self.wire().exited() }

    fn request(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        match method {
            // Prompts are events on this wire; there is no capability handshake to make.
            "client.capabilities" => Ok(json!({})),
            "session.create" => self.create(&params),
            "session.resume" => self.resume(&str_of(params.get("session_id"))),
            "session.history" => self.history(&str_of(params.get("session_id"))),
            "prompt.submit" => self.submit(&params),
            // A correction is fenced to the execution it was typed into. A stale generation is
            // refused, and the adapter then queues the text.
            "session.steer" => {
                let session = self.require()?;
                self.wire().request("session.steer", json!({ "session_id": session.session_id, "text": str_of(params.get("text")), "execution_generation": session.generation }))
            }
            "session.interrupt" => {
                let session = self.require()?;
                self.wire().request("session.interrupt", json!({ "session_id": session.session_id, "execution_generation": session.generation }))
            }
            // Closing the link detaches; the session belongs to the gateway and outlives it.
            "session.close" => self.detach(Some("client_close")),
            "config.set" => self.set_config(&params),
            "session.title" => self.mutate("rename", &json!({ "title": str_of(params.get("title")) }), false),
            "session.compress" => {
                let focus = str_of(params.get("focus_topic"));
                self.mutate("compress", &if focus.is_empty() { json!({}) } else { json!({ "focus": focus }) }, true)
            }
            // Everything else is the same verb on both wires.
            _ => self.wire().request(method, params),
        }
    }

    /// Answer a chat-side prompt. The synthesized prompt frames carry the prompt id as their id,
    /// which is the key back to the fenced `…respond` verb; anything else is an answer to a real
    /// server→client request (sudo, secret), which this wire still speaks.
    fn respond(&self, id: &Value, result: Value) {
        let key = id.as_str().map(str::to_string).unwrap_or_else(|| id.to_string());
        let control = self.controls.lock().ok().and_then(|mut controls| controls.remove(&key));
        let Some(control) = control else {
            self.wire().respond(id, result);
            return;
        };
        if control.approval {
            let choice = if str_of(result.get("choice")).is_empty() { "deny".to_string() } else { str_of(result.get("choice")) };
            let _ = self.wire().request("approval.respond", json!({
                "session_id": control.session_id, "execution_generation": control.generation, "prompt_id": control.prompt_id, "choice": choice,
            }));
            return;
        }
        // Canonical prompts arrive one question per card, so one answer settles one prompt.
        let answers = result.get("answers").filter(|value| value.is_object()).cloned().unwrap_or(json!({}));
        let answer = answers.get(&control.prompt_id).map(|value| str_of(Some(value))).filter(|value| !value.is_empty())
            .or_else(|| answers.as_object().and_then(|map| map.values().find_map(|value| value.as_str()).map(str::to_string)))
            .unwrap_or_default();
        let _ = self.wire().request("clarify.respond", json!({
            "session_id": control.session_id, "execution_generation": control.generation, "prompt_id": control.prompt_id, "answer": answer,
        }));
    }

    fn ready(&self) -> Result<(), String> { self.wire().ready() }

    fn on_exit(&self, listener: Arc<dyn Fn(String) + Send + Sync>) { self.wire().on_exit(listener) }

    fn kill(&self) {
        // Leave as a viewer. An end_reason would close the conversation; the session belongs to
        // the gateway and outlives this link.
        let _ = self.detach(None);
        self.wire().kill();
    }
}
