//! Team pins and their read-only guests. A pin never copies a transcript or opens
//! an internal room chat. Page guests use the existing browser-bound guest store.
use axum::{extract::{Path,Request,State}, response::{IntoResponse,Response}, Json};
use serde_json::{Value,json};
use crate::{app::{AppState,error_response,object_body,read_json_body,require_grant,trusted_of},html_render::{self,document_response,is_render_id},pinned_pages::{Owner,PageError}};
use axum::http::{StatusCode,header::SET_COOKIE};

fn refusal(error:PageError)->Response{error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),error.code,&error.message,None)}
fn guest_refusal(error:crate::guests::GuestError)->Response{error_response(StatusCode::from_u16(error.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),error.code,&error.message,None)}
fn owner(state:&AppState,kind:&str,id:&str)->Result<Owner,Response>{
    let Some(owner)=Owner::of(kind,id)else{return Err(error_response(StatusCode::BAD_REQUEST,"invalid_owner","A page owner is a bot or a room",None));};
    let exists=match owner.kind{crate::pinned_pages::OwnerKind::Bot=>state.boards().bot(id).is_some(),crate::pinned_pages::OwnerKind::Room=>state.boards().room(id).is_some()};
    if !exists{return Err(error_response(StatusCode::NOT_FOUND,"no_owner","No such bot or room",None));}Ok(owner)
}
fn view(state:&AppState,page:crate::pinned_pages::Page)->Value{
    let guests=state.guests().list_for_page(&page.owner,&page.render_id).into_iter().map(|guest|json!({"id":guest.id,"expiresAt":guest.expires_at,"claimed":guest.browser_session=="bound"})).collect::<Vec<_>>();
    let mut value=serde_json::to_value(page).unwrap_or_default();if let Some(row)=value.as_object_mut(){row.insert("guests".into(),json!(guests));}value
}

pub async fn list(State(state):State<AppState>,Path((kind,owner_id)):Path<(String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal;}
    match owner(&state,&kind,&owner_id){Ok(owner)=>Json(json!({"pages":state.pages().for_owner(&owner).into_iter().map(|page|view(&state,page)).collect::<Vec<_>>() })).into_response(),Err(response)=>response}
}

pub async fn pin(State(state):State<AppState>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"boards.manage"){return refusal;}
    let body=match object_body(req,16*1024).await{Ok(body)=>body,Err(response)=>return response};
    let Some(kind)=body["owner"]["kind"].as_str()else{return error_response(StatusCode::BAD_REQUEST,"invalid_owner","A pin needs an owner",None);};
    let owner=match owner(&state,kind,body["owner"]["id"].as_str().unwrap_or("")){Ok(owner)=>owner,Err(response)=>return response};
    let Some(chat)=body["chatId"].as_str().and_then(|id|state.chats().get(id))else{return error_response(StatusCode::NOT_FOUND,"page_not_found","That page does not belong to this chat",None);};
    if chat.is_hidden() || chat.bot_identity().is_some() {return error_response(StatusCode::FORBIDDEN,"page_source_private","Pin a page from an ordinary bot chat, not an internal room or routine session",None);}
    let Some(render_id)=body["renderId"].as_str()else{return error_response(StatusCode::BAD_REQUEST,"invalid_request","A pin needs its render id",None);};
    let Some(reference)=chat.items().into_iter().find(|item|item["htmlRender"]["id"].as_str()==Some(render_id)&&item["kind"]=="tool").and_then(|item|item.get("htmlRender").cloned())else{return error_response(StatusCode::NOT_FOUND,"page_not_found","That page does not belong to this chat",None);};
    if html_render::read(&state.config().state_dir,render_id).is_none(){return error_response(StatusCode::NOT_FOUND,"page_not_found","The page is no longer stored",None);}
    match state.pages().pin(&owner,reference).await{Ok(page)=>(StatusCode::CREATED,Json(view(&state,page))).into_response(),Err(error)=>refusal(error)}
}

pub async fn unpin(State(state):State<AppState>,Path((kind,owner_id,render_id)):Path<(String,String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"boards.manage"){return refusal;}
    let owner=match owner(&state,&kind,&owner_id){Ok(owner)=>owner,Err(response)=>return response};
    if !is_render_id(&render_id){return error_response(StatusCode::NOT_FOUND,"page_not_pinned","That page is not pinned here",None);}
    match state.pages().unpin(&owner,&render_id).await{
        Ok(true)=>{for link in state.guests().list_for_page(&owner,&render_id){state.guests().revoke(&link.id);}Json(json!({"ok":true})).into_response()},
        Ok(false)=>error_response(StatusCode::NOT_FOUND,"page_not_pinned","That page is not pinned here",None),
        Err(error)=>refusal(error),
    }
}

pub async fn document(State(state):State<AppState>,Path((kind,owner_id,render_id)):Path<(String,String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal;}
    let owner=match owner(&state,&kind,&owner_id){Ok(owner)=>owner,Err(response)=>return response};
    match state.pages().list(&owner,&render_id){Ok(page)=>document_response(html_render::read(&state.config().state_dir,&page.render_id),true),Err(error)=>refusal(error)}
}

/// Whether that render is a version of a page pinned to this bot or room; the refusal to send when it is not.
#[allow(clippy::result_large_err)]
pub fn pinned(state:&AppState,kind:&str,owner_id:&str,render_id:&str)->Result<(),Response>{
    pinned_page(state,kind,owner_id,render_id).map(|_|())
}
/// One pin, looked up by its owner: an owner that does not exist has pinned nothing, so both answer `page_not_pinned`.
fn pinned_page(state:&AppState,kind:&str,owner_id:&str,render_id:&str)->Result<(Owner,crate::pinned_pages::Page),Response>{
    let Some(owner)=Owner::of(kind,owner_id)else{return Err(error_response(StatusCode::BAD_REQUEST,"invalid_owner","A page owner is a bot or a room",None));};
    let page=state.pages().list(&owner,render_id).map_err(refusal)?;Ok((owner,page))
}

pub async fn create_guest(State(state):State<AppState>,Path((kind,owner_id,render_id)):Path<(String,String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"boards.manage"){return refusal;}
    let (owner,page)=match pinned_page(&state,&kind,&owner_id,&render_id){Ok(found)=>found,Err(response)=>return response};
    match state.guests().create_page(&owner,&render_id,&page.title){Ok((guest,token))=>(StatusCode::CREATED,Json(json!({"guest":guest,"url":format!("/page-guest/{token}")}))).into_response(),Err(error)=>guest_refusal(error)}
}

pub async fn revoke_guest(State(state):State<AppState>,Path((kind,owner_id,render_id,guest_id)):Path<(String,String,String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"boards.manage"){return refusal;}
    let owner=match owner(&state,&kind,&owner_id){Ok(owner)=>owner,Err(response)=>return response};
    let found=state.guests().list_for_page(&owner,&render_id).into_iter().any(|guest|guest.id==guest_id);
    if found&&state.guests().revoke(&guest_id){Json(json!({"ok":true})).into_response()}else{error_response(StatusCode::NOT_FOUND,"guest_not_found","No active page guest link can be revoked",None)}
}

fn page_for_key(state:&AppState,req:&Request)->Result<(crate::pinned_pages::Page,String),Response>{
    let trusted=trusted_of(req).ok_or_else(||error_response(StatusCode::BAD_REQUEST,"invalid_request","Missing trust context",None))?;
    let Some(key)=state.security().guest_browser_key(&trusted.headers,&trusted.trust.authority)else{return Err(error_response(StatusCode::UNAUTHORIZED,"guest_required","No active guest session admitted",None));};
    let view=state.guests().session(&key).map_err(guest_refusal)?;
    let target=state.guests().page_target(&view.id).map_err(guest_refusal)?;
    let page=state.pages().list(&target.owner,&target.render_id).map_err(|_|error_response(StatusCode::GONE,"guest_expired","This page was unpinned; its guest link has been revoked",None))?;
    Ok((page,key))
}
pub async fn guest(State(state):State<AppState>,req:Request)->Response{
    match page_for_key(&state,&req){Ok((page,key))=>{let expires_at=state.guests().session(&key).map(|guest|guest.expires_at).unwrap_or(0);Json(json!({"title":page.title,"expiresAt":expires_at,"page":view(&state,page)})).into_response()},Err(response)=>response}
}
pub async fn guest_document(State(state):State<AppState>,Path(render_id):Path<String>,req:Request)->Response{
    match page_for_key(&state,&req){Ok((page,_))=>{if !page.versions.iter().any(|version|version.id==render_id){return error_response(StatusCode::NOT_FOUND,"page_not_found","That version does not belong to this shared page",None);}document_response(html_render::read(&state.config().state_dir,&render_id),false)},Err(response)=>response}
}

pub async fn redeem(State(state):State<AppState>,req:Request)->Response{
    let trusted=match trusted_of(&req){Some(trusted)=>trusted,None=>return error_response(StatusCode::BAD_REQUEST,"invalid_request","Missing trust context",None)};
    let old=state.security().guest_browser_key(&trusted.headers,&trusted.trust.authority);
    // Any JSON without a token is a link nobody holds, so it is answered as one rather than as a bad request.
    let body=match read_json_body(req,8*1024).await{Ok(body)=>body,Err(response)=>return response};
    let token=body.get("token").and_then(Value::as_str).unwrap_or("");
    match state.guests().redeem(token,old.as_deref()){
        Ok((view,browser_key)) if view.page.is_some()=>{
            let cookie=state.security().issue_guest_cookie(&trusted.trust.authority,!trusted.trust.local,&browser_key,crate::security::now_ms());
            let mut response=Json(json!({"guest":view})).into_response();if let Ok(cookie)=cookie.parse(){response.headers_mut().insert(SET_COOKIE,cookie);}response
        },
        Ok(_)=>error_response(StatusCode::FORBIDDEN,"wrong_guest","This guest link opens a chat",None),
        Err(error)=>guest_refusal(error),
    }
}

pub async fn chat_document(State(state):State<AppState>,Path((id,render_id)):Path<(String,String)>,req:Request)->Response{
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal;}
    let Some(chat)=state.chats().get(&id)else{return error_response(StatusCode::NOT_FOUND,"chat_not_found","No such chat",None);};
    if !is_render_id(&render_id)||!chat.items().into_iter().any(|item|item["kind"]=="tool"&&item["htmlRender"]["id"].as_str()==Some(render_id.as_str())){return error_response(StatusCode::NOT_FOUND,"no_page","No such page",None);}
    document_response(html_render::read(&state.config().state_dir,&render_id),true)
}
