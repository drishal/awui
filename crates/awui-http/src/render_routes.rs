//! Agent-page browser routes: the guarded Chromium capture of a stored page and the
//! per-chat `browser_action`. Token scope, schema and transcript ownership are enforced
//! here (unchanged); `render_browser.rs` supplies the bounded driver. Its `DriverError`
//! carries TS's own status and code — a page action's `selector_ambiguous` /
//! `navigation_blocked` / `not_editable` / `invalid_input` stay distinct, never flattened.
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::response::IntoResponse;

use crate::app::{AppState, chat_or_404, error_response, object_body, require_grant, trusted_of};
use crate::html_render::{is_render_id,read};
use crate::render_browser::{self,ActionRequest};
use serde_json::{Value,json};

/// Map a driver refusal to the wire response TS's global error mapper would produce.
fn driver_refusal(error: render_browser::DriverError) -> Response {
    error_response(error.status, error.code, &error.message, None)
}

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
    let state_dir=state.config().state_dir.clone();
    if action=="close"{
        // The page's own context goes, never the shared browser another chat may be using.
        return match render_browser::close_page(&state_dir,&chat.chat_id,render_id).await{
            Ok(())=>axum::Json(json!({"renderId":render_id,"action":"close","elements":[],"console":[]})).into_response(),
            Err(error)=>driver_refusal(error),
        }
    }
    // Only this chat's own stored document is served; there is never an arbitrary URL.
    let Some(html)=render_browser::read_page(&state_dir,render_id)else{return error_response(StatusCode::NOT_FOUND,"render_missing","The agent's saved page could not be found",None)};
    let request=ActionRequest{chat_id:&chat.chat_id,render_id,input:&body,html:&html};
    let report=match render_browser::action(&state_dir,request).await{Ok(report)=>report,Err(error)=>return driver_refusal(error)};
    let mut answer=json!({"renderId":render_id,"action":action,"elements":report.elements,"console":report.console});
    if let Some(image)=report.image_base64.as_deref().and_then(render_browser::remember_png){
        answer["image"]=json!({"id":image["id"],"url":format!("/api/images/{}",image["id"].as_str().unwrap_or(""))});
    }
    axum::Json(answer).into_response()
}

fn valid_theme(theme:Option<&Value>)->bool{
    let Some(theme)=theme else{return true};
    let Some(theme)=theme.as_object().filter(|theme|theme.keys().all(|key|matches!(key.as_str(),"appearance"|"variables")))else{return false};
    matches!(theme.get("appearance").and_then(Value::as_str),Some("light"|"dark")) && theme.get("variables").and_then(Value::as_object).is_some_and(|vars|vars.len()<=20&&vars.iter().all(|(key,value)|matches!(key.as_str(),"--bg"|"--surface"|"--surface-2"|"--border"|"--text"|"--text-2"|"--muted"|"--accent"|"--accent-fg"|"--accent-hover"|"--link"|"--danger"|"--warn"|"--ok"|"--info"|"--orange"|"--thinking"|"--font-sans"|"--font-mono")&&value.as_str().is_some_and(|v|v.len()<=128)))
}

/// The backend preview of an owning chat's stored page, requested by a signed-in reader.
pub async fn preview(State(state):State<AppState>,Path((id,render_id)):Path<(String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal}
    let chat=match chat_or_404(&state,&id){Ok(chat)=>chat,Err(response)=>return response};
    if !is_render_id(&render_id)||!chat.items().into_iter().any(|item|item["kind"]=="tool"&&item["htmlRender"]["id"].as_str()==Some(render_id.as_str())){return error_response(StatusCode::NOT_FOUND,"render_missing","That page is not in this chat",None)}
    capture(&state,&render_id,req).await
}

/// The same picture of one version of a pinned page, for a client that cannot host the live document.
pub async fn pinned_preview(State(state):State<AppState>,Path((kind,owner_id,render_id)):Path<(String,String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal}
    if let Err(refusal)=crate::page_routes::pinned(&state,&kind,&owner_id,&render_id){return refusal}
    capture(&state,&render_id,req).await
}

/// Draw a stored page the caller may read, as the request's theme and size ask, and keep the PNG in the image store.
async fn capture(state:&AppState,render_id:&str,req:Request)->Response{
    if read(&state.config().state_dir,render_id).is_none(){return error_response(StatusCode::NOT_FOUND,"render_missing","That page is no longer in the render store",None)}
    let body=match object_body(req,16*1024).await{Ok(body)=>body,Err(response)=>return response};
    if !matches!(body.get("appearance").and_then(Value::as_str),Some("light"|"dark")){return error_response(StatusCode::BAD_REQUEST,"invalid_request","appearance: light or dark",None)};
    let Some(theme)=body.get("theme").and_then(Value::as_object).filter(|theme|theme.len()<=32&&theme.iter().all(|(key,value)|key.starts_with("--")&&key.len()<=64&&key.bytes().all(|byte|byte==b'-'||byte.is_ascii_lowercase()||byte.is_ascii_digit())&&value.as_str().is_some_and(|value|value.len()<=1000&&!value.contains([';','{','}']))))else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","theme: at most 32 bounded CSS variables",None)};
    let appearance=body.get("appearance").and_then(Value::as_str).unwrap_or("dark");
    // `width` asks for the whole page at a client's frame width, `scale` in its screen's pixels.
    let fit=match body.get("width"){
        None=>None,
        Some(width)=>{
            let scale=body.get("scale").map_or(Some(1.0),Value::as_f64).filter(|scale|(1.0..=3.0).contains(scale));
            let (Some(width),Some(scale))=(width.as_u64().filter(|width|(200..=2000).contains(width)),scale)else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","width: 200 to 2000 CSS pixels; scale: 1 to 3",None)};
            Some(render_browser::Fit{width:width as u32,scale})
        }
    };
    let html=render_browser::read_page(&state.config().state_dir,render_id).unwrap_or_default();
    let preview=match render_browser::preview(&state.config().state_dir,&html,&Value::Object(theme.clone()),appearance,fit).await{Ok(preview)=>preview,Err(error)=>return driver_refusal(error)};
    let Some(stored)=render_browser::remember_png(&preview.image_base64)else{return error_response(StatusCode::UNPROCESSABLE_ENTITY,"preview_failed","The browser produced no image for this page",None)};
    axum::Json(json!({"id":stored["id"],"url":format!("/api/images/{}",stored["id"].as_str().unwrap_or("")),"console":preview.console,"width":preview.width,"height":preview.height})).into_response()
}
