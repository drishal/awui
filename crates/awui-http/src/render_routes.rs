//! Browser routes stay explicit refusals until a real bounded Chromium driver exists.
//! A DOM parser cannot execute a document's controls, inline assets, theme, or scripts,
//! so it must not claim parity with `render-browser.ts` and `render-preview.ts`.
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::response::IntoResponse;

use crate::app::{AppState, chat_or_404, error_response, not_ported, object_body, require_grant, trusted_of};
use crate::html_render::{is_render_id,read};
use serde_json::Value;

/// The callback accepts only its own chat's scoped render token, never a browser cookie.
pub async fn action(State(state):State<AppState>,req:Request)->Response{
    let token=req.headers().get("x-awui-render-token").and_then(|value|value.to_str().ok()).unwrap_or("");
    let chat=crate::app::render_token_chat(&state,token);
    let Some(chat)=chat else{return error_response(StatusCode::FORBIDDEN,"bad_render_token","Not this chat's render token",None)};
    let body=match object_body(req,16*1024).await{Ok(body)=>body,Err(response)=>return response};
    let Some(input)=body.as_object().filter(|_|chat.bot_identity().is_none()&&!chat.side_meta().is_some())else{return error_response(StatusCode::FORBIDDEN,"bad_render_token","Not this chat's render token",None)};
    if input.keys().any(|key|!matches!(key.as_str(),"renderId"|"action"|"selector"|"value"|"amount"|"theme")){return error_response(StatusCode::BAD_REQUEST,"invalid_request","Unrecognized render action field",None)}
    let Some(action)=input.get("action").and_then(Value::as_str).filter(|action|matches!(*action,"snapshot"|"click"|"fill"|"scroll"|"screenshot"|"close"))else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","action: a known page action is required",None)};
    let Some(render_id)=input.get("renderId").and_then(Value::as_str).filter(|id|is_render_id(id))else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","renderId: a stored page id is required",None)};
    if !chat.items().into_iter().any(|item|item["kind"]=="tool"&&item["htmlRender"]["id"].as_str()==Some(render_id)){return error_response(StatusCode::NOT_FOUND,"render_missing","The supplied chat did not publish this page",None)}
    let selector_forbidden=(action=="click"&&input.get("selector").is_none())||(action!="snapshot"&&action!="click"&&action!="fill"&&input.contains_key("selector"))||(action!="fill"&&input.contains_key("value"))||(action!="scroll"&&input.contains_key("amount"))||(action!="snapshot"&&action!="screenshot"&&input.contains_key("theme"));
    if selector_forbidden{return error_response(StatusCode::BAD_REQUEST,"invalid_request","Fields from another render action are not accepted",None)}
    let selector_ok=match action{"click"|"fill"=>input.get("selector").and_then(Value::as_str).is_some_and(|s|!s.trim().is_empty()&&s.len()<=512),"snapshot"=>input.get("selector").is_none_or(|value|value.as_str().is_some_and(|s|!s.trim().is_empty()&&s.len()<=512)),_=>true};
    if !selector_ok{return error_response(StatusCode::BAD_REQUEST,"invalid_request","selector: 1-512 characters are required for this action",None)}
    if action=="fill"&&!input.get("value").and_then(Value::as_str).is_some_and(|value|value.chars().count()<=4096){return error_response(StatusCode::BAD_REQUEST,"invalid_request","value: at most 4096 characters",None)}
    if action=="scroll"&&!input.get("amount").and_then(Value::as_i64).is_some_and(|amount|(-10000..=10000).contains(&amount)){return error_response(StatusCode::BAD_REQUEST,"invalid_request","amount: an integer from -10000 to 10000",None)}
    if (action=="snapshot"||action=="screenshot")&&!valid_theme(input.get("theme")){return error_response(StatusCode::BAD_REQUEST,"invalid_request","theme: appearance and bounded variables are required",None)}
    if action=="close"{
        // Closing is a state transition with no screenshot; it is safe to idempotently acknowledge
        // until the bounded browser cache lands; there is no browser page to pretend exists here.
        return axum::Json(serde_json::json!({"renderId":render_id,"action":"close","elements":[],"console":[]})).into_response()
    }
    not_ported(&format!("POST /api/render/action ({action}): Chromium page driver"))
}

fn valid_theme(theme:Option<&Value>)->bool{
    let Some(theme)=theme else{return true};
    let Some(theme)=theme.as_object().filter(|theme|theme.keys().all(|key|matches!(key.as_str(),"appearance"|"variables")))else{return false};
    matches!(theme.get("appearance").and_then(Value::as_str),Some("light"|"dark")) && theme.get("variables").and_then(Value::as_object).is_some_and(|vars|vars.len()<=20&&vars.iter().all(|(key,value)|matches!(key.as_str(),"--bg"|"--surface"|"--surface-2"|"--border"|"--text"|"--text-2"|"--muted"|"--accent"|"--accent-fg"|"--accent-hover"|"--link"|"--danger"|"--warn"|"--ok"|"--info"|"--orange"|"--thinking"|"--font-sans"|"--font-mono")&&value.as_str().is_some_and(|v|v.len()<=128)))
}

/// Preview access and ownership are still enforced even when the machine has no driver.
pub async fn preview(State(state):State<AppState>,Path((id,render_id)):Path<(String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal}
    let chat=match chat_or_404(&state,&id){Ok(chat)=>chat,Err(response)=>return response};
    if !is_render_id(&render_id)||!chat.items().into_iter().any(|item|item["kind"]=="tool"&&item["htmlRender"]["id"].as_str()==Some(render_id.as_str())){return error_response(StatusCode::NOT_FOUND,"render_missing","That page is not in this chat",None)}
    if read(&state.config().state_dir,&render_id).is_none(){return error_response(StatusCode::NOT_FOUND,"render_missing","That page is no longer in the render store",None)}
    let body=match object_body(req,16*1024).await{Ok(body)=>body,Err(response)=>return response};
    if !matches!(body.get("appearance").and_then(Value::as_str),Some("light"|"dark")){return error_response(StatusCode::BAD_REQUEST,"invalid_request","appearance: light or dark",None)}
    let Some(_theme)=body.get("theme").and_then(Value::as_object).filter(|theme|theme.len()<=32&&theme.iter().all(|(key,value)|key.starts_with("--")&&key.len()<=64&&key.bytes().all(|byte|byte==b'-'||byte.is_ascii_lowercase()||byte.is_ascii_digit())&&value.as_str().is_some_and(|value|value.len()<=1000&&!value.contains([';','{','}']))))else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","theme: at most 32 bounded CSS variables",None)};
    not_ported("POST /api/chats/{id}/html-render/{renderId}/preview: bounded Chromium capture")
}
