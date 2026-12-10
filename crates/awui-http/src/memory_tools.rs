//! Bot-memory proposals through the existing chat request endpoint.
//!
//! `memory_propose` only asks; Accept, Edit, or Decline on the originating chat is
//! the sole writer. The row and its undo record survive before the card settles.
use std::{collections::HashMap,path::{Path,PathBuf},sync::{Arc,Mutex}};
use awui_harness::{chats::Chat,types::InteractionRequest};
use awui_orchestrate::{lifecycle::OrchestrationError,tools::ToolOutput};
use serde_json::{Value,json};
use crate::boards::{BotRecord,memory::{MemoryProposal,MemoryStore,RowKind,SECRET_REFUSAL}};

#[derive(Clone)]
pub struct MemoryTools {
    store: Arc<MemoryStore>,
    _state_dir: PathBuf,
    refusals: Arc<Mutex<HashMap<String,String>>>,
}
fn error(code:&str,message:impl Into<String>)->OrchestrationError{OrchestrationError::new(code,message.into())}
fn now()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0,|time|time.as_millis()as i64)}
fn kind_of(value:&str)->Result<RowKind,OrchestrationError>{match value{ "rule"=>Ok(RowKind::Rule),"preference"=>Ok(RowKind::Preference),"worklog"=>Ok(RowKind::Worklog),_=>Err(error("invalid_request","kind must be rule, preference, or worklog"))}}
fn card(proposal:&MemoryProposal,name:&str)->InteractionRequest {
    let kind=match proposal.kind{RowKind::Rule=>"Rule",RowKind::Preference=>"Preference",RowKind::Worklog=>"Work log"};
    InteractionRequest{id:format!("mem-{}",proposal.id),kind:"select".into(),title:"Remember this?".into(),message:Some(format!("{kind} for {name}: {}",proposal.text)),options:Some(vec!["Accept".into(),"Edit".into(),"Decline".into()]),option_details:None,secret:None,created_at:proposal.created_at}
}
fn owns(proposal:&MemoryProposal,chat:&Chat)->bool{proposal.chat_id==chat.chat_id||proposal.session_id.is_some()&&proposal.session_id==chat.session_id()}
pub fn publish_card(chat:&Chat,proposal:&MemoryProposal,name:&str) {
    let request=card(proposal,name);
    // These are local proposals rather than a harness-originated request. Harness adapters
    // remember the callback only through their normalized Request event.
    chat.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(request));
}
impl MemoryTools {
    pub fn with_store(state_dir:&Path,store:Arc<MemoryStore>)->Self{Self{store,_state_dir:state_dir.to_path_buf(),refusals:Arc::new(Mutex::new(HashMap::new()))}}
    fn refuse(&self,chat:&Chat,request_id:&str,proposal:&MemoryProposal,reason:String){
        if let Ok(mut refusals)=self.refusals.lock(){if refusals.len()>=32{if let Some(id)=refusals.keys().next().cloned(){refusals.remove(&id);}}refusals.insert(proposal.id.clone(),reason.clone());}
        let _=self.store.set_proposal_state(&proposal.id,"declined");
        chat.settle_orchestration_request(request_id,&format!("Not saved: {reason}"));
        self.store.refuse(&proposal.id,reason);
    }
    pub async fn propose(&self,chat:Arc<Chat>,bot:BotRecord,secret_repeat:bool,arguments:Value)->Result<ToolOutput,OrchestrationError>{
        let id=bot.id.clone();let kind=kind_of(arguments.get("kind").and_then(Value::as_str).unwrap_or(""))?;
        let text=arguments.get("text").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if secret_repeat{return Err(error("secret_refused",SECRET_REFUSAL))}
        if bot.auto_accept_worklog&&kind==RowKind::Worklog&&!chat.read_only_harness()&&chat.config_json().get("permissionMode").and_then(Value::as_str)!=Some("read-only"){
            let change=self.store.apply_row(&id,&json!({"op":"add","kind":"worklog","text":text})).await?;
            return Ok(ToolOutput{text:format!("Saved to {}'s work log (Undo in the bot editor's Memory tab).",bot.name),data:json!({"botId":id,"kind":kind,"state":"applied","changeId":change["change"]["id"]}),truncated:false})
        }
        let proposal=self.store.propose(&id,kind,&text,&chat.chat_id,chat.session_id()).await?;
        publish_card(&chat,&proposal,&bot.name);
        let wait=arguments.get("waitMs").and_then(Value::as_u64).unwrap_or(300_000).min(300_000);
        let deadline=tokio::time::Instant::now()+std::time::Duration::from_millis(wait);
        let settled=loop {
            let settled=self.store.proposal(&proposal.id).await.unwrap_or(proposal.clone());
            if settled.state!="pending" || tokio::time::Instant::now()>=deadline {break settled;}
            let _=tokio::time::timeout_at(deadline,self.store.notified()).await;
        };
        if settled.state=="pending"{return Ok(ToolOutput{text:format!("Still waiting for the person to answer Remember this? (“{text}”). Ask again later, or the person answers the card on this chat."),data:json!({"botId":id,"kind":kind,"state":"pending","proposalId":proposal.id}),truncated:false})}
        if settled.state=="applied"{return Ok(ToolOutput{text:format!("Saved to {}'s memory (Undo in the bot editor's Memory tab).",bot.name),data:json!({"botId":id,"kind":kind,"state":"applied","proposalId":proposal.id}),truncated:false})}
        if let Some(reason)=self.store.refusal(&proposal.id){return Ok(ToolOutput{text:format!("Not saved: {reason}"),data:json!({"botId":id,"kind":kind,"state":settled.state,"proposalId":proposal.id}),truncated:false})}
        Ok(ToolOutput{text:format!("The person declined that memory (“{text}”); nothing was saved."),data:json!({"botId":id,"kind":kind,"state":settled.state,"proposalId":proposal.id}),truncated:false})
    }
    pub async fn answer(&self,chat:Arc<Chat>,_bot:Option<BotRecord>,secret_repeat:bool,request_id:&str,answer:&Value)->bool{
        if !request_id.starts_with("mem-")||!chat.pending_requests().iter().any(|request|request["id"]==request_id){return false}
        if !matches!(answer["kind"].as_str(),Some("select")|Some("input")|Some("cancel")){return false}
        let edit=request_id.ends_with("-edit");let id=if edit{&request_id[4..request_id.len()-5]}else{&request_id[4..]};
        let Some(proposal)=self.store.proposal(id).await else{chat.settle_orchestration_request(request_id,"Cancelled");return true};
        if proposal.state!="pending" || !owns(&proposal,&chat) {chat.settle_orchestration_request(request_id,"Cancelled");return true}
        if !edit && answer["kind"]=="select" && answer["value"]=="Edit" {
            let text=proposal.text.clone();
            chat.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(InteractionRequest{id:format!("{request_id}-edit"),kind:"input".into(),title:"Edit memory".into(),message:Some(text),options:None,option_details:None,secret:None,created_at:now()}));
            return true
        }
        if edit && answer["kind"]!="input" {self.refuse(&chat,request_id,&proposal,"that edit did not arrive as text".into());return true}
        let text=if edit{answer.get("value").and_then(Value::as_str).unwrap_or("").trim().to_string()}else{proposal.text.clone()};
        if text.is_empty(){self.refuse(&chat,request_id,&proposal,"that row was empty".into());return true}
        if secret_repeat {
            self.refuse(&chat,request_id,&proposal,SECRET_REFUSAL.into());
            chat.note(SECRET_REFUSAL, None);
            return true
        }
        if !edit && !(answer["kind"]=="select" && answer["value"]=="Accept"){
            let _=self.store.set_proposal_state(id,"declined").await;chat.settle_orchestration_request(request_id,"Declined");return true
        }
        let row=match self.store.apply_row(&proposal.bot_id,&json!({"op":"add","kind":format_kind(proposal.kind),"text":text})).await {
            Ok(row)=>row,Err(error)=>{self.refuse(&chat,request_id,&proposal,error.message);return true},
        };
        let _=self.store.set_proposal_state(id,"applied").await;
        chat.settle_orchestration_request(request_id,"Saved");
        self.store.refusal(&row["change"]["id"].as_str().unwrap_or(""));
        true
    }
    pub async fn restore(&self,chat:&Arc<Chat>,bot:Option<BotRecord>){
        let name=bot.map_or_else(||"Deleted bot".into(),|bot|bot.name);
        for proposal in self.store.pending_for(&chat.chat_id,chat.session_id().as_deref()).await {publish_card(chat,&proposal,&name);}
    }
}
fn format_kind(kind:RowKind)->&'static str{match kind{RowKind::Rule=>"rule",RowKind::Preference=>"preference",RowKind::Worklog=>"worklog"}}
