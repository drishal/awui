//! Token-gated callbacks for the harness children, plus Active-work's task reads.
//! This file owns only HTTP. It does not own tasks, transcripts, credentials, or chat opens.

use axum::{
    extract::{Path, Request, State},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use http_body_util::BodyExt as _;
use serde_json::{Value, json};
use awui_orchestrate::{
    lifecycle::OrchestrationError,
    tools::{self, McpCallOutcome, McpDeps},
};
use crate::{app::{AppState, query_param, require_grant, trusted_of}, orchestration::{ORCH_TOKEN_HEADER, OrchestrationService}};

pub fn refusal(status: StatusCode, code: &str, message: &str) -> Response {
    (status, axum::Json(json!({"ok":false,"code":code,"message":message}))).into_response()
}
fn bad_token() -> Response { refusal(StatusCode::UNAUTHORIZED, "bad_orch_token", "Not a live chat's orchestration token") }

fn service_for<'a>(state: &'a AppState, req:&Request) -> Result<&'a OrchestrationService, Response> {
    let Some(service)=state.orchestration() else {return Err(refusal(StatusCode::NOT_FOUND,"orch_off","Orchestration is not wired on this server"))};
    if !service.enabled() {return Err(refusal(StatusCode::NOT_FOUND,"orch_off","Orchestration is turned off in config.yml (orchestration.enabled)"))};
    if !service.reserved(req.headers().get(ORCH_TOKEN_HEADER).and_then(|s|s.to_str().ok()).unwrap_or("")) {return Err(bad_token())}
    Ok(service)
}
fn caller(state:&AppState,req:&Request)->Result<std::sync::Arc<awui_harness::chats::Chat>,Response>{
    let service=service_for(state,req)?;
    let token=req.headers().get(ORCH_TOKEN_HEADER).and_then(|s|s.to_str().ok()).unwrap_or("");
    if service.token_expired(&token) {return Err(refusal(StatusCode::UNAUTHORIZED,"orch_token_expired","This chat's tool token expired; restart the chat to get a new one"))};
    service.caller(&token).ok_or_else(bad_token)
}
fn failure(error:OrchestrationError)->Response {
    let status=match error.code.as_str() {
        "bad_orch_token"|"orch_token_expired"=>StatusCode::UNAUTHORIZED,
        "caller_read_only"|"mode_escalation_denied"|"not_your_task"|"not_your_bot"|"not_minebot"|"not_a_bot"|"not_top_level"=>StatusCode::FORBIDDEN,
        "secret_refused"|"memory_full"=>StatusCode::UNPROCESSABLE_ENTITY,
        "too_many_proposals"|"memory_limit"=>StatusCode::TOO_MANY_REQUESTS,
        "unknown_task"|"unknown_tool"|"chat_not_found"|"no_integration"|"no_pr"|"no_watch"|"no_bot"|"not_handed_off"|"no_such_turn"|"unknown_recipe"=>StatusCode::NOT_FOUND,
        "busy"|"cannot_send"|"send_failed"|"task_not_running"|"already_settled"|"lead_moved"|"worker_changed"|"head_moved"|"dirty_checkout"|"wrong_workspace"|"unreviewed"|"uncommitted"|"unapplied"|"moved"|"worktree_refused"|"apply_failed"|"changed_since_apply"|"watch_exists"|"watch_limit"|"no_failure"|"no_session"|"already_replaced"|"unsafe_replace"=>StatusCode::CONFLICT,
        "workspace_gone"|"worktree_gone"|"source_gone"=>StatusCode::GONE,
        "patch_too_large"=>StatusCode::PAYLOAD_TOO_LARGE,
        "review_off"=>StatusCode::NOT_IMPLEMENTED,
        // `unsupported` is 501 for an unwired tool and 409 when memory or the web tools are off (orchestrator.ts).
        "unsupported" if error.message.starts_with("Memory is off")||error.message.starts_with("Web tools")=>StatusCode::CONFLICT,
        "too_many_calls"|"too_many_tasks"|"max_depth"=>StatusCode::TOO_MANY_REQUESTS,
        "web_failed"=>StatusCode::BAD_GATEWAY,
        "web_timeout"=>StatusCode::GATEWAY_TIMEOUT,
        "unsupported"=>StatusCode::NOT_IMPLEMENTED,
        _=>StatusCode::BAD_REQUEST,
    };
    refusal(status,&error.code,&error.message)
}
async fn body(req:Request)->Result<Vec<u8>,Response>{
    let data=req.into_body().collect().await.map_err(|_|refusal(StatusCode::BAD_REQUEST,"invalid_request","Could not read the request"))?.to_bytes();
    if data.len()>512*1024{return Err(refusal(StatusCode::PAYLOAD_TOO_LARGE,"too_large","Expected at most 512 kb"))}
    Ok(data.to_vec())
}

pub async fn tools(State(state):State<AppState>, req:Request)->Response {
    let Some(service)=state.orchestration() else{return refusal(StatusCode::NOT_FOUND,"orch_off","Orchestration is not wired on this server")};
    if !service.enabled() {return refusal(StatusCode::NOT_FOUND,"orch_off","Orchestration is turned off in config.yml (orchestration.enabled)")}
    let token=req.headers().get(ORCH_TOKEN_HEADER).and_then(|s|s.to_str().ok()).unwrap_or("");
    if !service.reserved(&token) {return bad_token()}
    axum::Json(tools::CatalogueDocument {tools:service.tools_for(&token),instructions:tools::instructions()}).into_response()
}

pub async fn prompts(State(state):State<AppState>, req:Request)->Response {
    let service=match service_for(&state,&req) {Ok(service)=>service,Err(refusal)=>return refusal};
    let only=req.uri().query().and_then(|query|query.strip_prefix("name="));
    match service.prompts(only).await {
        Ok(prompts) => axum::Json(json!({"prompts":prompts.into_iter().map(|prompt|json!({"name":prompt.name,"description":prompt.description,"text":prompt.text})).collect::<Vec<_>>() })).into_response(),
        Err(error) => failure(error),
    }
}

pub async fn call(State(state):State<AppState>, req:Request)->Response {
    let chat=match caller(&state,&req){Ok(chat)=>chat,Err(refusal)=>return refusal};
    let input=match body(req).await.and_then(|bytes|serde_json::from_slice::<Value>(&bytes).map_err(|_|refusal(StatusCode::BAD_REQUEST,"invalid_request","Expected a JSON object"))){
        Ok(value)=>value,Err(refusal)=>return refusal,
    };
    let name=input.get("tool").and_then(Value::as_str).unwrap_or("");
    if name.is_empty()||name.len()>64||input.as_object().is_none_or(|object|object.keys().any(|key|!matches!(key.as_str(),"tool"|"args"))) {return refusal(StatusCode::BAD_REQUEST,"invalid_request","tool must contain 1-64 characters; only tool and args are accepted")}
    if let Err(error)=state.orchestration().expect("caller implies service").count_call(&chat) {return failure(error)}
    if name=="schedule_heartbeat" {
        return heartbeat_call(&state, &chat, &input.get("args").cloned().unwrap_or(json!({}))).await;
    }
    match state.orchestration().expect("caller implies service").call(chat,name.to_string(),input.get("args").cloned().unwrap_or(json!({}))).await {
        Ok(result)=>axum::Json(json!({"ok":true,"text":result.text,"data":result.data,"truncated":result.truncated})).into_response(),
        Err(error)=>failure(error),
    }
}

/// Scheduling is side-effecting server state, so validate it here. The validated
/// caller chat supplies ownerHarnessId/ownerNativeId and workspacePath; the input
/// cannot redirect the heartbeat into a different session.
async fn heartbeat_call(state:&AppState,chat:&std::sync::Arc<awui_harness::chats::Chat>,input:&Value)->Response{
    if let Some(lineage)=chat.lineage()
        && lineage.get("kind").and_then(Value::as_str)==Some("delegate") {
        return refusal(StatusCode::FORBIDDEN,"delegated_caller","A delegated worker cannot schedule a heartbeat; the chat that delegated this task can schedule one for itself")
    }
    let Some(object)=input.as_object() else{return refusal(StatusCode::BAD_REQUEST,"invalid_request","Expected a JSON object")};
    if object.keys().any(|key|!matches!(key.as_str(),"name"|"prompt"|"intervalMs"|"maxRuns"|"cancelId")){return refusal(StatusCode::BAD_REQUEST,"invalid_request","Unknown heartbeat field")}
    let Some(session_id)=chat.session_id() else{return refusal(StatusCode::CONFLICT,"no_session","Start the chat before creating a heartbeat")};
    let prefix=format!("{}:",chat.harness_id);
    let Some(native)=session_id.strip_prefix(&prefix) else{return refusal(StatusCode::NOT_FOUND,"unknown_task","No such heartbeat in this chat")};
    if let Some(id)=object.get("cancelId").and_then(Value::as_str){
        if id.is_empty()||id.len()>64{return refusal(StatusCode::BAD_REQUEST,"invalid_request","cancelId: at most 64 characters")}
        if !state.heartbeats().lock().await.cancel(id,&chat.harness_id,native).await{return refusal(StatusCode::NOT_FOUND,"unknown_task","No such heartbeat in this chat")}
        return (StatusCode::OK,axum::Json(json!({"ok":true,"text":"Heartbeat cancelled.","data":{"cancelled":true}}))).into_response()
    }
    let Some(name)=object.get("name").and_then(Value::as_str).map(str::trim).filter(|name|!name.is_empty()&&name.chars().count()<=80) else {return refusal(StatusCode::BAD_REQUEST,"invalid_request","name: 1-80 characters")};
    let Some(prompt)=object.get("prompt").and_then(Value::as_str).map(str::trim).filter(|prompt|!prompt.is_empty()&&prompt.chars().count()<=32000) else {return refusal(StatusCode::BAD_REQUEST,"invalid_request","prompt: 1-32000 characters")};
    let Some(interval)=object.get("intervalMs").and_then(Value::as_i64).filter(|value|(5*60_000..=24*60*60_000).contains(value)) else {return refusal(StatusCode::BAD_REQUEST,"invalid_request","intervalMs: 5 minutes to 24 hours")};
    let max_runs=object.get("maxRuns").and_then(Value::as_i64).filter(|value|(1..=10_000).contains(value));
    match state.heartbeats().lock().await.save((&chat.harness_id,native,&chat.workspace.path),name,prompt,interval,max_runs,now_ms()).await {
        Ok(beat)=>{
            let body=json!({"id":beat.id,"name":beat.name,"prompt":beat.prompt,"intervalMs":beat.interval_ms,"maxRuns":beat.max_runs,"nextRunAt":beat.next_run_at,"ownerSessionId":session_id,"source":"runtime","kind":"heartbeat"});
            (StatusCode::OK,axum::Json(json!({"ok":true,"text":"Heartbeat scheduled.","data":body}))).into_response()
        }
        Err(reason)=>refusal(StatusCode::CONFLICT,"heartbeat_limit",&reason)
    }
}

fn now_ms()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|duration|duration.as_millis()as i64).unwrap_or(0)}

/// The browser edits the same durable proposal as `plan_workers`; confirmation alone runs it.
pub async fn get_plan(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal}
    let Some(chat)=state.chats().get(&id)else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration()else{return axum::Json(json!({"plan":null})).into_response()};
    match service.latest_plan(chat).await{Ok(plan)=>axum::Json(json!({"plan":plan})).into_response(),Err(error)=>failure(error)}
}
async fn plan_body(req:Request)->Result<Value,Response>{
    let bytes=body(req).await?;
    let input:Value=serde_json::from_slice(&bytes).map_err(|_|refusal(StatusCode::BAD_REQUEST,"invalid_request","Expected a JSON object"))?;
    if input.as_object().is_none_or(|object|object.keys().any(|key|!matches!(key.as_str(),"planId"|"title"|"tasks"|"maxParallel"))){return Err(refusal(StatusCode::BAD_REQUEST,"invalid_request","Only planId, title, tasks and maxParallel are accepted"))}
    Ok(input)
}
pub async fn save_plan(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.write"){return refusal}
    let input=match plan_body(req).await{Ok(input)=>input,Err(response)=>return response};
    let Some(chat)=state.chats().get(&id)else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration()else{return refusal(StatusCode::NOT_IMPLEMENTED,"orchestration_off","Plans are not wired on this server")};
    let mut args=input;args["action"]=json!("save");
    match service.call(chat,"plan_workers".into(),args).await{Ok(output)=>(StatusCode::CREATED,axum::Json(json!({"state":output.data["state"],"planId":output.data["planId"],"plan":output.data["plan"]}))).into_response(),Err(error)=>plan_failure(error)}
}
pub async fn act_plan(State(state):State<AppState>,Path((id,action)):Path<(String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.write"){return refusal}
    let bytes=match body(req).await{Ok(bytes)=>bytes,Err(response)=>return response};
    let input:Value=match serde_json::from_slice(&bytes){Ok(input)=>input,Err(_)=>return refusal(StatusCode::BAD_REQUEST,"invalid_request","Expected a JSON object")};
    if input.as_object().is_none_or(|object|object.keys().any(|key|key!="planId")){return refusal(StatusCode::BAD_REQUEST,"invalid_request","Only planId is accepted")}
    if !matches!(action.as_str(),"confirm"|"cancel"){return refusal(StatusCode::NOT_FOUND,"not_found","No such plan action")}
    let Some(chat)=state.chats().get(&id)else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration()else{return refusal(StatusCode::NOT_IMPLEMENTED,"orchestration_off","Plans are not wired on this server")};
    match service.call(chat,"plan_workers".into(),json!({"action":action,"planId":input.get("planId")})).await{Ok(output)=>axum::Json(json!({"state":output.data["state"],"plan":output.data["plan"],"taskIds":output.data["taskIds"]})).into_response(),Err(error)=>plan_failure(error)}
}
fn plan_failure(error:OrchestrationError)->Response{
    let status=match error.code.as_str(){
        "invalid_plan"|"scope_collision"| "cycle" =>StatusCode::UNPROCESSABLE_ENTITY,
        "unknown_plan"=>StatusCode::NOT_FOUND,
        "plan_not_draft"|"plan_failed"=>StatusCode::CONFLICT,
        _=>return failure(error),
    };
    refusal(status,if error.code=="cycle"{"invalid_plan"}else{&error.code},&error.message)
}

pub async fn list_tasks(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal}
    let Some(chat)=state.chats().get(&id) else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration() else{return axum::Json(json!({"tasks":[]})).into_response()};
    axum::Json(json!({"tasks":service.tasks_json(&chat).await})).into_response()
}

pub async fn cancel_task(State(state):State<AppState>,Path((id,task)):Path<(String,String)>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.write"){return refusal}
    let Some(chat)=state.chats().get(&id) else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration() else{return refusal(StatusCode::NOT_FOUND,"unknown_task","No such delegated task")};
    match service.cancel(chat,&task).await {Ok(task)=>axum::Json(json!({"task":task})).into_response(),Err(error)=>failure(error)}
}

pub async fn review_check(State(state):State<AppState>,Path((id,task)):Path<(String,String)>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal}
    let Some(chat)=state.chats().get(&id) else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration() else{return refusal(StatusCode::NOT_IMPLEMENTED,"review_off","Reviews are not wired on this server")};
    match service.review_check(chat,&task).await{Ok(value)=>axum::Json(value).into_response(),Err(error)=>failure(error)}
}
pub async fn review_decide(State(state):State<AppState>,Path((id,task)):Path<(String,String)>,req:Request)->Response {
    let trusted=trusted_of(&req);
    if let Some(refusal)=require_grant(&state,trusted.as_ref(),"workspaces.manage"){return refusal}
    if let Some(refusal)=crate::app::require_this_machine(trusted.as_ref(),crate::app::MACHINE_CHECKOUT){return refusal}
    let bytes=match body(req).await{Ok(bytes)=>bytes,Err(response)=>return response};
    let input:Value=match serde_json::from_slice(&bytes){Ok(input)=>input,Err(_)=>return refusal(StatusCode::BAD_REQUEST,"invalid_request","Expected a JSON object")};
    let decision=input.get("decision").and_then(Value::as_str).unwrap_or("").to_string();
    let note=input.get("note").and_then(Value::as_str).unwrap_or("");
    let workspace=input.get("workspaceId").and_then(Value::as_str).unwrap_or("");
    if !matches!(decision.as_str(),"apply"|"discard")||note.chars().count()>2000{return refusal(StatusCode::BAD_REQUEST,"invalid_request","decision must be apply or discard; note may contain at most 2000 characters")}
    let Some(chat)=state.chats().get(&id) else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration() else{return refusal(StatusCode::NOT_IMPLEMENTED,"review_off","Reviews are not wired on this server")};
    match service.decide_review(chat,&task,&decision,note,workspace).await{Ok(value)=>axum::Json(value).into_response(),Err(error)=>failure(error)}
}
pub async fn unreview(State(state):State<AppState>,Path((id,task)):Path<(String,String)>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"workspaces.manage"){return refusal}
    let Some(chat)=state.chats().get(&id) else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration() else{return refusal(StatusCode::NOT_IMPLEMENTED,"review_off","Reviews are not wired on this server")};
    match service.unreview(chat,&task).await{Ok(value)=>axum::Json(value).into_response(),Err(error)=>failure(error)}
}
pub async fn review_diff(State(state):State<AppState>,Path((id,task)):Path<(String,String)>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal}
    let file=query_param(&req,"path").unwrap_or_default();
    let Some(chat)=state.chats().get(&id) else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration() else{return refusal(StatusCode::NOT_IMPLEMENTED,"review_off","Reviews are not wired on this server")};
    match service.diff_review(chat,&task,&file).await{Ok(value)=>axum::Json(value).into_response(),Err(error)=>failure(error)}
}
pub async fn review_cleanup(State(state):State<AppState>,Path((id,task)):Path<(String,String)>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"workspaces.manage"){return refusal}
    let Some(chat)=state.chats().get(&id) else{return refusal(StatusCode::NOT_FOUND,"chat_not_found","No such chat")};
    let Some(service)=state.orchestration() else{return refusal(StatusCode::NOT_IMPLEMENTED,"review_off","Reviews are not wired on this server")};
    match service.cleanup_review(chat,&task).await{Ok(value)=>axum::Json(value).into_response(),Err(error)=>failure(error)}
}

pub async fn mcp_no_stream(_req:Request)->Response {
    (StatusCode::METHOD_NOT_ALLOWED,[(header::ALLOW,HeaderValue::from_static("POST"))],axum::body::Body::empty()).into_response()
}

/// Streamable HTTP MCP: every request is one JSON-RPC message, never a stale tool session.
pub async fn mcp(State(state):State<AppState>,req:Request)->Response {
    let Some(service)=state.orchestration() else{return refusal(StatusCode::NOT_FOUND,"orch_off","Orchestration is not wired on this server")};
    if !service.enabled(){return refusal(StatusCode::NOT_FOUND,"orch_off","Orchestration is turned off in config.yml (orchestration.enabled)")}
    let token=req.headers().get(header::AUTHORIZATION).and_then(|value|value.to_str().ok()).and_then(|value|value.strip_prefix("Bearer ")).unwrap_or("").to_string();
    if !service.reserved(&token) {return bad_token()}
    let bytes=match body(req).await {Ok(bytes)=>bytes,Err(response)=>return response};
    let message:Value=match serde_json::from_slice(&bytes) {
        Ok(message)=>message,
        Err(_)=>return (StatusCode::BAD_REQUEST,axum::Json(json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}))).into_response(),
    };
    let chat=service.caller(&token);
    if tools::is_tool_call(&message)&&chat.is_none(){
        if service.token_expired(&token) {return refusal(StatusCode::UNAUTHORIZED,"orch_token_expired","This chat's tool token expired; restart the chat to get a new one")}
        return bad_token()
    }
    let service=service.clone();
    let prompts=service.prompts(None).await.unwrap_or_default();
    let deps=McpDeps {
        tools:service.tools_for(&token),
        instructions:tools::instructions(),
        prompts,
        call:move |name,args| {
            let service=service.clone();let chat=chat.clone();
            async move {match chat {
                Some(chat)=>match async {service.count_call(&chat)?;service.call(chat,name,args).await}.await {Ok(out)=>McpCallOutcome::from(out),Err(error)=>McpCallOutcome::from(error)},
                None=>McpCallOutcome::from(OrchestrationError::new("bad_orch_token","Not a live chat's orchestration token")),
            }}
        },
    };
    let answer=tools::answer_mcp(message,&deps).await;
    match answer.body {Some(result)=>(StatusCode::from_u16(answer.status).unwrap_or(StatusCode::OK),axum::Json(result)).into_response(),None=>StatusCode::from_u16(answer.status).unwrap_or(StatusCode::ACCEPTED).into_response()}
}
