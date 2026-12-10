//! Bot-memory reads and editor operations. Harvested resident notes come from
//! awui-orchestrate's bound identities, never from a caller-provided import list.
use axum::{extract::{Path,Request,State},http::StatusCode,Json,Router,routing::get,response::{IntoResponse,Response}};
use awui_orchestrate::lifecycle::OrchestrationError;
use serde_json::{Value,json};
use crate::{app::{AppState,error_response,require_grant,trusted_of},boards::memory::{AboutYou,BotMemory}};

pub(crate) fn routes()->Router<AppState>{
    Router::new()
        .route("/api/bot-memory/about",get(read_about).put(write_about))
        .route("/api/bots/{id}/memory",get(read_memory).put(write_memory))
        .route("/api/bots/{id}/memory/import",axum::routing::post(import_memory))
        .route("/api/bots/{id}/memory/rows",axum::routing::post(memory_row))
        .route("/api/bots/{id}/memory/changes",get(memory_changes))
        .route("/api/bots/{id}/memory/changes/{changeId}/undo",axum::routing::post(undo_memory))
}
fn refuse(error:OrchestrationError)->Response{
    let status=match error.code.as_str(){"memory_limit"=>StatusCode::TOO_MANY_REQUESTS,"no_bot"|"no_resident"=>StatusCode::NOT_FOUND,"secret_refused"|"memory_full"=>StatusCode::UNPROCESSABLE_ENTITY,_=>StatusCode::BAD_REQUEST};
    crate::app::domain_error_response(status,error.code,&error.message)
}
fn bot_error(status:StatusCode)->Response{error_response(status,"no_bot","No such bot",None)}
fn bot_id(state:&AppState,id:&str)->Result<crate::boards::BotRecord,Response>{state.boards().bot(id).ok_or_else(||bot_error(StatusCode::NOT_FOUND))}
fn unknown(state:&AppState,id:&str)->bool{state.boards().bot(id).is_none()}
fn object(value:Value)->Result<serde_json::Map<String,Value>,Response>{value.as_object().cloned().ok_or_else(||error_response(StatusCode::BAD_REQUEST,"invalid_request","Expected an object body",None))}
fn exact_keys(body:&serde_json::Map<String,Value>,allowed:&[&str])->Result<(),Response>{
    if body.keys().any(|key|!allowed.contains(&key.as_str())){Err(error_response(StatusCode::BAD_REQUEST,"invalid_request","An unknown field is not allowed",None))}else{Ok(())}
}
fn grant(state:&AppState,request:&Request,write:bool)->Result<(),Response>{
    if let Some(result)=require_grant(state,trusted_of(request).as_ref(),if write{"boards.manage"}else{"chat.read"}){Err(result)}else{Ok(())}
}

async fn read_about(State(state):State<AppState>,req:Request)->Response{
    if let Err(response)=grant(&state,&req,false){return response;}
    Json(state.boards().memory().about().await).into_response()
}
async fn write_about(State(state):State<AppState>,req:Request)->Response{
    if let Err(response)=grant(&state,&req,true){return response;}
    let Ok(body)=crate::app::object_body(req,32*1024).await else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Expected an object body",None)};
    let Ok(body)=object(body)else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Expected an object body",None)};
    if let Err(response)=exact_keys(&body,&["name","timezone","languages"]){return response;}
    let about=AboutYou{name:body.get("name").and_then(Value::as_str).unwrap_or("").trim().into(),timezone:body.get("timezone").and_then(Value::as_str).unwrap_or("").trim().into(),languages:body.get("languages").and_then(Value::as_str).unwrap_or("").trim().into()};
    match state.boards().memory().save_about(about).await{Ok(about)=>Json(about).into_response(),Err(error)=>refuse(error)}
}
async fn read_memory(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response{
    if let Err(response)=grant(&state,&req,false){return response;}
    if unknown(&state,&id){return bot_error(StatusCode::NOT_FOUND);}
    Json(state.boards().memory().get(&id).await).into_response()
}
async fn write_memory(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response{
    if let Err(response)=grant(&state,&req,true){return response;}
    let Ok(_)=bot_id(&state,&id)else{return bot_error(StatusCode::NOT_FOUND);};
    let Ok(body)=crate::app::object_body(req,256*1024).await else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Expected an object body",None)};
    let Ok(body)=object(body.clone())else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Expected an object body",None)};
    if let Err(response)=exact_keys(&body,&["rules","preferences","worklog"]){return response;}
    let Ok(mut memory)=serde_json::from_value::<BotMemory>(Value::Object(body.clone()))else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Memory needs rules, preferences, and worklog rows",None)};
    for (key,max) in [("rules",50),("preferences",50),("worklog",200)]{
        let Some(rows)=body.get(key)else{continue};let Some(rows)=rows.as_array()else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Memory collections must be arrays",None)};
        if rows.len()>max || rows.iter().any(|row|row.as_str().is_none_or(|row|row.trim().is_empty()||row.trim().chars().count()>500)){return error_response(StatusCode::BAD_REQUEST,"invalid_request","Memory rows must be 1-500 characters inside their list cap",None)}
        if key=="rules"{memory.rules=rows.iter().map(|row|row.as_str().unwrap_or("").trim().to_string()).collect();}else if key=="preferences"{memory.preferences=rows.iter().map(|row|row.as_str().unwrap_or("").trim().to_string()).collect();}else{memory.worklog=rows.iter().map(|row|row.as_str().unwrap_or("").trim().to_string()).collect();}
    }
    match state.boards().memory().save(&id,memory).await{Ok(saved)=>Json(saved).into_response(),Err(error)=>refuse(error)}
}
async fn import_memory(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response{
    if let Err(response)=grant(&state,&req,true){return response;}
    let Ok(_)=bot_id(&state,&id)else{return bot_error(StatusCode::NOT_FOUND);};
    let Ok(body)=crate::app::object_body(req,32*1024).await else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Expected an object body",None)};
    let body=body.as_object().cloned().unwrap_or_default();if let Err(response)=exact_keys(&body,&["residentName"]){return response;}
    let Some(name)=body.get("residentName").and_then(Value::as_str).map(str::trim).filter(|name|!name.is_empty())else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","residentName is required",None)};
    let Some(orchestration)=state.orchestration()else{return error_response(StatusCode::NOT_IMPLEMENTED,"unsupported","Residents are not wired on this server",None)};
    let notes=match orchestration.bound_resident_notes(&id,name).await{Ok(notes)=>notes,Err(error)=>return refuse(error)};
    match state.boards().memory().import_notes(&id,notes).await{Ok(report)=>Json(report).into_response(),Err(error)=>refuse(error)}
}
async fn memory_row(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response{
    if let Err(response)=grant(&state,&req,true){return response;}
    let Ok(_)=bot_id(&state,&id)else{return bot_error(StatusCode::NOT_FOUND);};
    let Ok(body)=crate::app::object_body(req,32*1024).await else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Expected an object body",None)};
    let Some(op)=body.get("op").and_then(Value::as_str)else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","A row operation is required",None)};
    if !matches!(body.get("kind").and_then(Value::as_str),Some("rule"|"preference"|"worklog")) {return error_response(StatusCode::BAD_REQUEST,"invalid_request","A row kind is rule, preference, or worklog",None);}
    if op=="pin" && body.get("kind").and_then(Value::as_str)==Some("rule") {return error_response(StatusCode::BAD_REQUEST,"invalid_request","Only a preference or work-log row can be pinned",None);}
    if matches!(op,"delete"|"pin"|"edit") && !body.get("index").is_some_and(Value::is_u64){return error_response(StatusCode::BAD_REQUEST,"invalid_request","A row index is a nonnegative integer",None);}
    if matches!(op,"add"|"edit") && !body.get("text").and_then(Value::as_str).is_some_and(|text|!text.trim().is_empty()&&text.trim().chars().count()<=500){return error_response(StatusCode::BAD_REQUEST,"invalid_request","A row text must be 1-500 characters",None);}
    let allowed=match op{"add"=>vec!["op","kind","text"],"edit"=>vec!["op","kind","index","text"],"delete"|"pin"=>vec!["op","kind","index"],_=>return error_response(StatusCode::BAD_REQUEST,"invalid_request","A row operation is add, edit, delete, or pin",None)};
    let Some(body_obj)=body.as_object()else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Expected an object body",None)};if let Err(response)=exact_keys(body_obj,&allowed){return response;}
    match state.boards().memory().apply_row(&id,&body).await{Ok(result)=>Json(result).into_response(),Err(error)=>refuse(error)}
}
async fn memory_changes(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response{
    if let Err(response)=grant(&state,&req,false){return response;}
    if unknown(&state,&id){return bot_error(StatusCode::NOT_FOUND);}
    Json(json!({"changes":state.boards().memory().changes(&id).await})).into_response()
}
async fn undo_memory(State(state):State<AppState>,Path((id,change_id)):Path<(String,String)>,req:Request)->Response{
    if let Err(response)=grant(&state,&req,true){return response;}
    let Ok(_)=bot_id(&state,&id)else{return bot_error(StatusCode::NOT_FOUND);};
    match state.boards().memory().undo(&id,&change_id).await{Ok(saved)=>Json(saved).into_response(),Err(error)=>refuse(error)}
}
