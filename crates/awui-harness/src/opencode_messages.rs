//! OpenCode's model/agent catalogs and stored messages as awui's shapes
//! (`opencode-messages.ts`). Wire-only provider credentials are not read.
use serde_json::{Value, json};

/// `provider/model`, as the protocol's model key names it.
pub fn model_key(reference: &Value) -> Option<String> {
    let provider = reference.get("providerID")?.as_str()?;
    let id = reference.get("id")?.as_str()?;
    (!provider.is_empty() && !id.is_empty()).then(|| format!("{provider}/{id}"))
}

/// The variant override; `default` is OpenCode's own choice, not a level.
pub fn level_of(reference: &Value) -> Option<String> {
    match reference.get("variant").and_then(Value::as_str) {
        Some(level) if !level.is_empty() && level != "default" => Some(level.to_string()),
        _ => None,
    }
}

/// Selectable conversation roles: subagents and hidden title generators stay out.
pub fn primary_agents(raw: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    for agent in raw.as_array().into_iter().flatten().take(64) {
        if agent.get("mode").and_then(Value::as_str) != Some("primary") || agent.get("hidden").and_then(Value::as_bool) == Some(true) { continue; }
        let Some(id) = agent.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) else { continue };
        if out.iter().any(|existing: &Value| existing.get("id").and_then(Value::as_str) == Some(id)) { continue; }
        out.push(json!({
            "id": id.chars().take(128).collect::<String>(),
            "label": agent.get("name").and_then(Value::as_str).unwrap_or(id).chars().take(80).collect::<String>(),
            "description": agent.get("description").and_then(Value::as_str).unwrap_or("").chars().take(400).collect::<String>(),
        }));
    }
    out
}

/// Stored messages as the rows a transcript draws: worded as the Pi family's message list, then folded by the
/// one history fold every such harness shares, so a stored call has the paths, category, line and diff a live one has.
pub fn transcript_of(messages: &[Value]) -> Vec<Value> { crate::history::messages_items(&pi_messages(messages), &[]) }

/// OpenCode's messages, oldest first, as the list the history fold reads (`transcriptOf`).
pub(crate) fn pi_messages(messages: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for message in messages {
        let created = message.get("time").and_then(|time| time.get("created")).cloned().unwrap_or(Value::Null);
        match message.get("type").and_then(Value::as_str) {
            Some("user") => {
                let mut content = vec![json!({"type":"text","text":message.get("text").and_then(Value::as_str).unwrap_or("")})];
                content.extend(message.get("files").and_then(Value::as_array).into_iter().flatten().filter(|file| is_image(file)).map(|_| json!({"type":"image"})));
                out.push(json!({"role":"user","content":content,"timestamp":created}));
            }
            Some("assistant") => {
                let (mut content, mut results) = (Vec::new(), Vec::new());
                for part in message.get("content").and_then(Value::as_array).into_iter().flatten() {
                    let text = part.get("text").and_then(Value::as_str).unwrap_or("");
                    match part.get("type").and_then(Value::as_str) {
                        Some("reasoning") if !text.is_empty() => content.push(json!({"type":"thinking","thinking":text})),
                        Some("text") if !text.is_empty() => content.push(json!({"type":"text","text":text})),
                        Some("tool") => {
                            let state = part.get("state").cloned().unwrap_or_else(|| json!({}));
                            let name = part.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or("tool");
                            content.push(json!({"type":"toolCall","id":part.get("id"),"name":name,"arguments":state.get("input").cloned().unwrap_or_else(|| json!({}))}));
                            // A call with no end recorded gets no result: the fold marks it unfinished.
                            if let Some(result) = stored_result(name, part, &state) { results.push(result); }
                        }
                        _ => {}
                    }
                }
                let mut row = json!({"role":"assistant","content":content,"timestamp":created});
                if let Some(model) = message.get("model").and_then(model_key) { row["model"] = json!(model); }
                if let Some(error) = message.get("error").filter(|error| error.is_object()) {
                    if error.get("type").and_then(Value::as_str) == Some("aborted") { row["stopReason"] = json!("aborted"); }
                    else { row["stopReason"] = json!("error"); row["errorMessage"] = error.get("message").cloned().unwrap_or(Value::Null); }
                }
                out.push(row);
                out.append(&mut results);
            }
            Some("compaction") if message.get("status").and_then(Value::as_str) != Some("failed") => out.push(json!({"role":"compactionSummary","timestamp":created})),
            Some("synthetic") => if let Some(job) = background_end(message) {
                // Told mid-run, it follows a call's result; after an answer it is what started the next run.
                let mut row = crate::jobs::job_end_message(&job, out.last().is_none_or(|last| last["role"] != "toolResult"));
                row["timestamp"] = created;
                out.push(row);
            },
            // idle, model-switched, agent-switched, system: nothing to draw.
            _ => {}
        }
    }
    out
}

/// The message OpenCode writes itself when a background command or subagent ends, read as the job's end;
/// `None` for its other synthetic messages (a restart, a goal, an instruction).
pub(crate) fn background_end(payload: &Value) -> Option<crate::jobs::BackgroundJob> {
    let metadata = payload.get("metadata")?;
    let word = |key: &str| metadata.get(key).and_then(Value::as_str).unwrap_or("");
    let source = word("source");
    let id = if word("shellID").is_empty() { word("childID") } else { word("shellID") };
    if !matches!(source, "shell" | "subagent") || id.is_empty() { return None }
    let body = payload.get("text").and_then(Value::as_str).unwrap_or("").trim_end();
    let body = body.strip_prefix("<background-result").and_then(|text| text.split_once(">\n")).and_then(|(_, text)| text.strip_suffix("</background-result>")).unwrap_or("").trim_end();
    let body = body.rsplit_once("\n\nExit code: ").filter(|(_, code)| !code.contains('\n')).map_or(body, |(body, _)| body);
    let label = payload.get("description").and_then(Value::as_str).unwrap_or("");
    let job = crate::jobs::ended_job(id, word("state"), label, "", metadata.get("exit").and_then(Value::as_i64), body);
    Some(crate::jobs::BackgroundJob { kind: if source == "shell" { "shell" } else { "task" }, ..job })
}

fn is_image(file: &Value) -> bool {
    let name = file.get("name").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    file.get("uri").and_then(Value::as_str).is_some_and(|uri| uri.starts_with("data:image/")) || [".png", ".jpg", ".jpeg", ".gif", ".webp"].iter().any(|end| name.ends_with(end))
}

/// A stored call's result once it ended: its words, whether it failed, and its structured side.
fn stored_result(name: &str, part: &Value, state: &Value) -> Option<Value> {
    let failed = match state.get("status").and_then(Value::as_str) { Some("error") => true, Some("completed") => false, _ => return None };
    let raw = if failed {
        let error = state.get("error");
        error.and_then(|error| error.get("message")).or(error).and_then(Value::as_str).filter(|text| !text.is_empty()).unwrap_or("Tool failed").to_string()
    } else {
        state.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|content| match content.get("type").and_then(Value::as_str) {
            Some("file") => Some(format!("[file {}]", content.get("uri").or_else(|| content.get("name")).and_then(Value::as_str).unwrap_or(""))),
            _ => content.get("text").and_then(Value::as_str).filter(|text| !text.is_empty()).map(str::to_string),
        }).collect::<Vec<_>>().join("\n")
    };
    // A completed render call carries its page on the marker line; the row shows the
    // words and the page card takes the reference.
    let (output, page) = if !failed && crate::render_token::is_html_render_call(name, &json!({})) { crate::render_token::split_render_marker(&raw) } else { (raw.clone(), None) };
    let mut details = delegation_results(name, state, &raw, failed).or_else(|| if failed { None } else { tool_details(state.get("metadata").unwrap_or(&Value::Null)) });
    if let Some(page) = page { details.get_or_insert_with(|| json!({}))["htmlRender"] = page; }
    let exit = state.get("metadata").and_then(|metadata| metadata.get("exit")).and_then(Value::as_i64);
    let mut result = json!({"role":"toolResult","toolCallId":part.get("id"),"toolName":name,"content":[{"type":"text","text":output}],
        "isError":failed || exit.is_some_and(|exit| exit != 0),"timestamp":part.get("time").and_then(|time| time.get("completed"))});
    if let Some(details) = details { result["details"] = details; }
    Some(result)
}

/// The ids of the session's prompts, oldest first: rewind and fork address a turn by them.
pub fn prompt_ids(messages: &[Value]) -> Vec<String> {
    messages.iter().filter(|message|message.get("type").and_then(Value::as_str)==Some("user"))
        .filter_map(|message|message.get("id").and_then(Value::as_str).map(str::to_string)).collect()
}

/// Result patches fold into the one unified diff the unchanged viewer parses.
pub fn tool_details(metadata: &Value) -> Option<Value> {
    let patches: Vec<&str> = metadata.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(|file| file.get("patch").and_then(Value::as_str)).filter(|patch| !patch.is_empty()).collect();
    let mut details = metadata.clone();
    if !patches.is_empty() { details["diff"] = json!(patches.join("\n")); }
    (!details.is_null()).then_some(details)
}

/// Whether a call's name is a delegation, accepting OpenCode's `<server>_<tool>` MCP form too: the
/// orchestration bridge's tool arrives as `awui-o-<id>_delegate_task`, not the bare name.
pub fn is_agent_call(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    crate::subagents::is_agent_tool(&lower)
        || crate::tool_kind::awui_opencode_family(&lower).is_some_and(|_| lower.ends_with("_delegate_task"))
        || crate::tool_kind::awui_opencode_family(&lower).is_some_and(|_| lower.ends_with("_delegate"))
}

/// A stored delegation call as its one run row: its child session is the run, and the agent and
/// status come from its arguments and metadata (the same shape the live fold writes).
pub fn delegation_results(name: &str, state: &Value, output: &str, failed: bool) -> Option<Value> {
    if !is_agent_call(name) { return None }
    let metadata = state.get("metadata").cloned().unwrap_or(Value::Null);
    let child = crate::opencode_updates::child(Some(&metadata))?;
    let status = if failed { "failed" } else if metadata.get("status").and_then(Value::as_str).is_some_and(|status|status.contains("running")) { "running" } else { "done" };
    let agent = state.get("input").and_then(|input|input.get("agent").or_else(||input.get("subagent_type"))).and_then(Value::as_str).unwrap_or("agent");
    let mut details = tool_details(&metadata)?;
    if let Some(fields) = details.as_object_mut() {
        fields.insert("results".to_string(), json!([{"id":child,"index":0,"agent":agent,"status":status,"output":if status == "running" { "" } else { output }}]));
    }
    Some(details)
}

/// The most recent todo call's list.
pub fn latest_todos(messages: &[Value]) -> Vec<crate::types::TodoItem> {
    for message in messages.iter().rev() {
        for part in message.get("content").and_then(Value::as_array).into_iter().flatten().rev() {
            if part.get("type").and_then(Value::as_str) != Some("tool") { continue; }
            let todos = part.get("state").and_then(|state| state.get("input")).and_then(|input| input.get("todos"));
            if let Some(todos) = todos { return crate::opencode_updates::todos_of(todos); }
        }
    }
    Vec::new()
}

/// What a reopened session's context holds: its last model call's own tokens. The session's totals count every
/// call's re-read prompt again and pass the window within a few turns. After a compaction nothing is known until the next call.
pub fn context_tokens(messages: &[Value]) -> u64 {
    messages.iter().rev()
        .take_while(|message| !(message.get("type").and_then(Value::as_str) == Some("compaction") && message.get("status").and_then(Value::as_str) != Some("failed")))
        .filter(|message| message.get("type").and_then(Value::as_str) == Some("assistant"))
        .map(|message| { let usage = usage_event(message); usage.input + usage.cache_read + usage.cache_write + usage.output })
        .find(|tokens| *tokens > 0).unwrap_or(0)
}
/// Models, context windows, and default thinking levels, without the provider's settings.
pub fn models(raw: &Value) -> (Vec<Value>, std::collections::BTreeMap<String, u64>) {
    let mut out = Vec::new();
    let mut windows = std::collections::BTreeMap::new();
    for model in raw.as_array().into_iter().flatten() {
        if model.get("enabled").and_then(Value::as_bool) == Some(false) { continue; }
        let Some(key) = model_key(model) else { continue };
        let levels: Vec<String> = model.get("variants").and_then(Value::as_array).into_iter().flatten()
            .filter_map(|level| level.get("id").and_then(Value::as_str))
            .filter(|level| !["", "none", "default"].contains(level))
            .map(str::to_string).collect();
        let provider = model.get("providerID").and_then(Value::as_str).unwrap_or("");
        let id = model.get("id").and_then(Value::as_str).unwrap_or("");
        let name = model.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or(id);
        let vision = model.get("capabilities").and_then(|caps| caps.get("input")).and_then(Value::as_array)
            .is_some_and(|input| input.iter().any(|value| value.as_str() == Some("image")));
        windows.insert(key.clone(), model.get("limit").and_then(|limit| limit.get("context")).and_then(Value::as_u64).unwrap_or(0));
        out.push(json!({"key": key, "provider": provider, "id": id, "name": name,
            "levels": levels, "reasoning": !levels.is_empty(), "vision": vision }));
    }
    (out, windows)
}

/// A session's model and primary role, for the config an open chat reads.

pub fn config_of(session: &Value, raw_models: &Value, raw_agents: &Value, default_model: &Value) -> Value {
    let model = session.get("model").unwrap_or(default_model);
    let key = model_key(model);
    let (models, _) = models(raw_models);
    let levels = key.as_ref().and_then(|key| models.iter().find(|model| model.get("key").and_then(Value::as_str) == Some(key)))
        .and_then(|model| model.get("levels").cloned()).unwrap_or_else(|| json!([]));
    let primary = primary_agents(raw_agents);
    let agent = session.get("agent").and_then(Value::as_str);
    json!({"model": key, "thinkingLevel": level_of(model), "models": models,
        "thinkingLevels": levels, "agent": agent, "agents": primary})
}

/// Compare structural floats, not bare integer coercion (step costs are fractional).
fn number(value: Option<&Value>) -> f64 { value.and_then(Value::as_f64).unwrap_or(0.0) }

/// One settled model call, as the aggregate report reads it.
pub fn usage_of(messages: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for message in messages {
        if message.get("type").and_then(Value::as_str) != Some("assistant") { continue; }
        let Some(tokens) = message.get("tokens") else { continue };
        let model = model_key(message.get("model").unwrap_or(&Value::Null));
        let at = message.get("time").map(|time| if number(time.get("completed")) != 0.0 { number(time.get("completed")) } else { number(time.get("created")) }).unwrap_or(0.0);
        out.push(json!({
            "at": at as i64, "model": model,
            "input": number(tokens.get("input")) as u64,
            "cachedInput": number(tokens.get("cache").and_then(|cache| cache.get("read"))) as u64,
            "cacheWrite": number(tokens.get("cache").and_then(|cache| cache.get("write"))) as u64,
            "output": number(tokens.get("output")) as u64 + number(tokens.get("reasoning")) as u64,
            "cost": message.get("cost").filter(|cost| cost.is_number()).cloned().unwrap_or(Value::Null),
        }));
    }
    out
}

/// Completed steps' newest usage: the sparkline records one new sample per step.
pub fn usage_event(data: &Value) -> crate::types::StepUsage {
    let tokens = data.get("tokens").unwrap_or(&Value::Null);
    crate::types::StepUsage {
        input: number(tokens.get("input")) as u64,
        output: number(tokens.get("output")) as u64 + number(tokens.get("reasoning")) as u64,
        cache_read: number(tokens.get("cache").and_then(|cache| cache.get("read"))) as u64,
        cache_write: number(tokens.get("cache").and_then(|cache| cache.get("write"))) as u64,
        cost: data.get("cost").and_then(Value::as_f64),
    }
}

/// A model reference as OpenCode accepts it on `/model` or creation.
pub fn reference_of(key: &str, level: Option<&str>) -> Option<Value> {
    let (provider, id) = key.split_once('/')?;
    if provider.is_empty() || id.is_empty() { return None; }
    Some(match level.filter(|level| !level.is_empty()) {
        Some(level) => json!({"providerID": provider, "id": id, "variant": level}),
        None => json!({"providerID": provider, "id": id}),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_reopened_context_is_the_last_calls_tokens_not_the_sessions_total() {
        let call = |input: u64| json!({"type":"assistant","tokens":{"input":input,"output":10,"reasoning":5,"cache":{"read":1000,"write":0}}});
        let unfinished = json!({"type":"assistant"});
        assert_eq!(context_tokens(&[call(100), call(200), unfinished.clone()]), 1215);
        assert_eq!(context_tokens(&[call(100), json!({"type":"compaction","status":"failed"})]), 1115);
        assert_eq!(context_tokens(&[call(100), json!({"type":"compaction","status":"completed"}), unfinished]), 0);
        assert_eq!(context_tokens(&[]), 0);
    }
    #[test]
    fn catalog_keeps_roles_and_hides_workers_and_provider_settings() {
        let raw = json!([{"providerID": "opencode", "id": "fast-free", "name": "Fast Free", "capabilities": {"input": ["text", "image"]}, "variants": [{"id": "low"},{"id":"high"},{"id":"none"}], "limit": {"context": 100000}, "settings": {"apiKey": "secret"}}]);
        let (models, _) = models(&raw);
        assert_eq!(models.len(), 1);
        assert_eq!(models[0]["levels"], json!(["low", "high"]));
        assert_eq!(models[0]["vision"], true);
        assert_eq!(models[0]["reasoning"], true);
        assert!(models[0].get("settings").is_none());
        let agents = primary_agents(&json!([
            {"id":"orchestrator", "name":"orchestrator", "mode":"primary"},
            {"id":"explorer", "mode":"subagent"}, {"id":"title", "mode":"primary", "hidden":true}
        ]));
        assert_eq!(agents[0]["id"], json!("orchestrator"));
    }
    #[test]
    fn a_stored_step_keeps_fractional_cost_and_cache() {
        let rows = usage_of(&[json!({"type":"assistant", "time":{"completed":2, "created":1}, "model":{"providerID":"opencode","id":"fast"}, "tokens":{"input":12,"output":3,"reasoning":1,"cache":{"read":4,"write":5}}, "cost":0.002})]);
        assert_eq!(rows[0]["cost"], json!(0.002));
        assert_eq!(rows[0]["output"], json!(4));
        assert_eq!(rows[0]["cachedInput"], json!(4));
        assert!(rows[0]["model"].as_str().unwrap().starts_with("opencode/"));
        assert_eq!(rows[0]["at"], json!(2));
        assert_eq!(rows[0]["input"], json!(12));
        assert_eq!(rows[0]["cacheWrite"], json!(5));
        assert_eq!(rows[0]["output"], json!(4));
        let unpriced = usage_of(&[json!({"type":"assistant", "time":{"completed":4,"created":1}, "model":{"providerID":"opencode","id":"slow"}, "tokens":{"input":0,"output":0,"cache":{"read":100,"write":10}}, "cost":null})]);
        assert_eq!(unpriced[0]["at"], json!(4));
        assert_eq!(unpriced[0]["cachedInput"], json!(100));
        assert_eq!(unpriced[0]["cacheWrite"], json!(10));
        assert_eq!(unpriced[0]["cost"], json!(null));
    }
    #[test]
    fn default_kind_only_filters_default_variants() {
        assert_eq!(level_of(&json!({"variant":"default"})), None);
        assert_eq!(level_of(&json!({"variant":"low"})), Some("low".to_string()));
        assert_eq!(reference_of("opencode/fast-free", Some("low")), Some(json!({"providerID":"opencode","id":"fast-free","variant":"low"})));
        assert_eq!(reference_of("opencode/fast-free", None), Some(json!({"providerID":"opencode","id":"fast-free"})));
    }
    /// Stored messages become the transcript rows the viewer draws: thinking, text, a call with its
    /// result, an interrupted step and a compaction, with no mirror row for idle/config messages.
    #[test]
    fn a_stored_session_becomes_its_rows() {
        let messages = vec![
            json!({"id":"u1","type":"user","time":{"created":1},"text":"Read README.md"}),
            json!({"id":"a1","type":"assistant","time":{"created":2},"model":{"providerID":"opencode","id":"m"},"content":[
                {"type":"reasoning","text":"read it"},
                {"type":"tool","id":"c1","name":"read","state":{"status":"completed","input":{"path":"README.md"},"content":[{"type":"text","text":"1: # Probe"}]},"time":{"completed":3}},
                {"type":"tool","id":"c2","name":"shell","state":{"status":"error","input":{"command":"false"},"error":{"message":"Denied"}}}
            ]}),
            json!({"id":"a2","type":"assistant","time":{"created":4},"content":[{"type":"text","text":"partial"}],"error":{"type":"aborted","message":"Step interrupted"}}),
            json!({"id":"i1","type":"idle","time":{"created":5},"outcome":"interrupted"}),
            json!({"id":"k1","type":"compaction","time":{"created":6},"status":"completed"}),
        ];
        let rows = transcript_of(&messages);
        assert_eq!(rows.iter().map(|row|row["kind"].as_str().unwrap()).collect::<Vec<_>>(),["user","assistant","tool","tool","assistant","notice"]);
        assert_eq!(rows[1]["thinking"],json!("read it"));
        assert_eq!(rows[2]["name"],json!("read"));
        assert_eq!(rows[2]["status"],json!("done"));
        assert_eq!(rows[2]["output"],json!("1: # Probe"));
        assert_eq!(rows[3]["status"],json!("error"));
        assert_eq!(rows[3]["output"],json!("Denied"));
        assert_eq!(rows[4]["error"],json!("Stopped"));
        // Every field the clients read without asking: a row without them stopped the web composer from drawing.
        for tool in &rows[2..4] { for field in ["id","args","output","truncated","category","summary","paths"] { assert!(!tool[field].is_null(), "{field} is missing: {tool}"); } }
        assert_eq!((&rows[2]["paths"],&rows[2]["category"],&rows[2]["summary"]),(&json!(["README.md"]),&json!("read"),&json!("README.md")));
        assert_eq!((&rows[3]["category"],&rows[3]["summary"]),(&json!("command"),&json!("false")));
        assert_eq!(prompt_ids(&messages),vec!["u1".to_string()]);
    }
    /// A stored edit keeps its patch as a diff, a command that exited badly says so, and a call cut off is unfinished.
    #[test]
    fn a_stored_call_keeps_its_diff_its_exit_and_its_missing_end() {
        let messages = vec![json!({"id":"a1","type":"assistant","time":{"created":1},"content":[
            {"type":"tool","id":"c1","name":"edit","state":{"status":"completed","input":{"path":"a.ts"},"content":[{"type":"text","text":"Edited"}],"metadata":{"files":[{"patch":"--- a/a.ts\n+++ b/a.ts\n@@ -1 +1,2 @@\n one\n+two\n"}]}}},
            {"type":"tool","id":"c2","name":"shell","state":{"status":"completed","input":{"command":"false"},"content":[],"metadata":{"exit":1}}},
            {"type":"tool","id":"c3","name":"shell","state":{"status":"running","input":{"command":"sleep 9"}}}
        ]})];
        let rows = transcript_of(&messages);
        assert_eq!(rows[0]["diffStat"],json!({"added":1,"removed":0}));
        assert_eq!((&rows[1]["status"],&rows[1]["exitCode"]),(&json!("error"),&json!(1)));
        assert_eq!(rows[2]["unfinished"],json!(true));
    }
    /// A completed render call's page is taken off its marker line into the row's details.
    #[test]
    fn a_stored_render_call_keeps_its_page() {
        let name = "awui-r-0123456789abcdef_render_html";
        let page = json!({"id":"0123456789abcdef0123456789abcdef","title":"A chart","height":300});
        let messages = vec![json!({"id":"a1","type":"assistant","content":[{"type":"tool","id":"c1","name":name,
            "state":{"status":"completed","input":{},"content":[{"type":"text","text":format!("Rendered\nawui-html-render: {page}")}]}}]})];
        let rows = transcript_of(&messages);
        let tool = rows.iter().find(|row|row["kind"]==json!("tool")).expect("the row");
        assert_eq!(tool["htmlRender"],page);
        assert!(!tool["output"].as_str().unwrap().contains("awui-html-render:"));
    }
    /// A stored delegation call keeps its child as one run row, as the live fold writes it.
    #[test]
    fn a_stored_delegation_carries_its_run() {
        let name = "subagent";
        let messages = vec![json!({"id":"a1","type":"assistant","content":[{"type":"tool","id":"c1","name":name,
            "state":{"status":"completed","input":{"agent":"explorer"},"content":[{"type":"text","text":"Found it"}],"metadata":{"sessionID":"ses_child","status":"completed"}}}]})];
        let tool = transcript_of(&messages).into_iter().find(|row|row["kind"]==json!("tool")).expect("the row");
        let run = &tool["subagents"]["runs"][0];
        assert_eq!(run["id"],json!("ses_child"));
        assert_eq!(run["agent"],json!("explorer"));
        assert_eq!(run["status"],json!("done"));
    }
    /// A tool whose name is not a delegation keeps no run row, however its metadata looks.
    #[test]
    fn a_plain_tool_is_not_a_delegation() {
        let messages = vec![json!({"id":"a1","type":"assistant","content":[{"type":"tool","id":"c1","name":"session/read",
            "state":{"status":"completed","input":{},"content":[{"type":"text","text":"body"}],"metadata":{"sessionID":"ses_child"}}}]})];
        let tool = transcript_of(&messages).into_iter().find(|row|row["kind"]==json!("tool")).expect("the row");
        assert!(tool.get("subagents").is_none());
    }
}
