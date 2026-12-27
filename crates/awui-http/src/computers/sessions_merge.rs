//! Read-only merged session and overview projection. The target remains the source of every row.
use serde_json::{Value, json};
use awui_link::protocol::{OverviewEvent, SessionListResponse};
use super::Computers;

pub async fn sessions(service:&Computers)->(Vec<Value>,Vec<Value>,Vec<String>){
    let mut sessions=Vec::new();let mut workspaces=Vec::new();let mut errors=Vec::new();
    for record in service.records(){
        if record.paused || record.outbound().is_some_and(|grant|!grant.allows(awui_link::protocol::Capability::SessionsRead)){continue;}
        let response=service.call(&record.fingerprint,awui_link::protocol::LinkMethod::SessionList,&awui_link::protocol::SessionListRequest{limit:None}).await;
        match response {Ok(response)=>{let (mut rows,mut folders)=tag(service,&record.fingerprint,response);sessions.append(&mut rows);workspaces.append(&mut folders);},Err(error)=>errors.push(error.message)}
    }
    (sessions,workspaces,errors)
}

fn tag(service:&Computers,id:&str,response:SessionListResponse)->(Vec<Value>,Vec<Value>){
    let computer=service.computer_info(id);
    let sessions=response.sessions.into_iter().map(|mut row|{
        let session_id=row.id.clone();
        row.id=format!("@{}/{}",short(service,id),session_id);
        let mut value=serde_json::to_value(&row).unwrap_or_else(|_|json!({}));
        value["workspaceId"]=json!(format!("@{}:{}",short(service,id),row.workspace_id));
        if let Some(chat)=value["liveChatId"].as_str(){value["proxyChatId"]=json!(chat);value["liveChatId"]=Value::Null;}
        value["computer"]=serde_json::to_value(&computer).unwrap_or(Value::Null);
        value["inbox"]=json!(false);
        value
    }).collect();
    let workspaces=response.workspaces.into_iter().map(|workspace|{
        let mut value=serde_json::to_value(&workspace).unwrap_or_else(|_|json!({}));
        value["id"]=json!(format!("@{}:{}",short(service,id),id));
        value["computer"]=serde_json::to_value(&computer).unwrap_or(Value::Null);value
    }).collect();
    (sessions,workspaces)
}
fn short(service:&Computers,id:&str)->String{service.local_record(id).map(|record|super::public_id(&record)).unwrap_or_else(||id.chars().take(8).collect())}

/// Every client lists its sessions again, as after a gap in the stream: a grant changed, so rows of that computer
/// may have come or gone without an event of their own.
pub async fn list_again(service:&Computers){service.remotes.publish_overview(json!({"type":"snapshot"})).await;}

pub async fn accept_overview(service:&Computers,id:&str,events:Vec<OverviewEvent>){
    let Some(computer)=service.computer_info(id)else{return};
    for mut event in events {
        event.summary.inbox=Some(false);
        event.summary.extra.insert("computer".into(),serde_json::to_value(&computer).unwrap_or(Value::Null));
        if let Some(ref native)=event.id {event.id=Some(format!("@{}/{}",short(service,id),native));}
        if let Some(ref chat)=event.summary.live_chat_id {event.summary.extra.insert("proxyChatId".into(),json!(chat));}
        event.summary.live_chat_id=None;
        if let Ok(value)=serde_json::to_value(&event){service.remotes.cache_overview(value.clone());service.remotes.publish_overview(value).await;}
    }
}

/// Merge changes to an already assembled value; ordering remains the local handler's responsibility.
pub fn append_sessions(payload:&mut Value,remote:Vec<Value>,workspaces:Vec<Value>,errors:Vec<String>){
        if !remote.is_empty()
            && let Some(rows)=payload["sessions"].as_array_mut()
        { rows.extend(remote); rows.sort_by(|a,b|b["updatedAt"].as_str().unwrap_or("").cmp(a["updatedAt"].as_str().unwrap_or(""))); }
    if let Some(rows)=payload["workspaces"].as_array_mut(){rows.extend(workspaces);}
    if !errors.is_empty()
        && let Some(rows)=payload["errors"].as_array_mut()
    { rows.extend(errors.into_iter().map(Value::String)); }
}
