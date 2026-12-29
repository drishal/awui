//! Durable routine proposals and their ordinary approval cards. A model only proposes;
//! the answer endpoint is the sole creation path. Ownership comes from the live Chat, never
//! from a caller-supplied bot id, and routine scheduling stays in the existing routine store.
use std::{collections::HashMap,path::{Path,PathBuf},sync::Arc};
use tokio::sync::{Mutex,Notify};
use serde_json::{Value,json};
use awui_harness::chats::Chat;
use awui_orchestrate::{lifecycle::OrchestrationError,propose::{Cadence,Proposal,State,Proposals as Store}};

#[derive(Clone)]
pub struct Proposals {
    store:Arc<Mutex<Store>>,
    board:Arc<crate::boards::Board>,
    state_dir:PathBuf,
    wake:Arc<Notify>,
    refusals:Arc<Mutex<HashMap<String,String>>>,
}
fn now()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0,|time|time.as_millis()as i64)}
fn error(code:&str,message:impl Into<String>)->OrchestrationError{OrchestrationError::new(code,message.into())}
fn secret(text:&str)->bool{
    let lower=text.to_ascii_lowercase();
    if ["ghp_","sk-","rk-","github_pat_","glpat-","bearer "].iter().any(|token|lower.contains(token)){return true}
    for name in ["api-key","api_key","credential","password","secret"] {
        let Some(at)=lower.find(name)else{continue};
        let value=lower[at+name.len()..].trim_start_matches([' ',':','=','-','_']);
        if value.chars().filter(|character|character.is_ascii_alphanumeric()).count()>=8{return true}
    }
    false
}
fn cadence(value:&Value)->Result<Cadence,OrchestrationError>{
    let kind=value.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind=="cron"{
        let expr=value.get("expr").and_then(Value::as_str).unwrap_or("").trim().to_string();
        let fields=expr.split_whitespace().collect::<Vec<_>>();
        if fields.len()!=5||expr.len()>120||fields.iter().any(|field|field.is_empty()||!field.chars().all(|c|c.is_ascii_digit()||matches!(c,'*'|'/'|','|'-'))||!field.chars().any(|c|c.is_ascii_digit()||c=='*')){
            return Err(error("invalid_request","A cron expression has five numeric or '*' fields"));
        }
        return Ok(Cadence::Cron{expr})
    }
    if kind!="interval"{return Err(error("invalid_request","schedule.kind must be interval or cron"))}
    let minutes=value.get("minutes").and_then(Value::as_u64).and_then(|minutes|u32::try_from(minutes).ok()).unwrap_or(0);
    awui_orchestrate::propose::interval(minutes)
}
fn save_cadence(cadence:&Cadence)->crate::routines::Cadence{
    match cadence{
        Cadence::Hourly{minute}=>crate::routines::Cadence::Hourly{minute:i64::from(*minute)},
        Cadence::Daily{hour,minute}=>crate::routines::Cadence::Daily{hour:i64::from(*hour),minute:i64::from(*minute)},
        Cadence::Weekdays{hour,minute}=>crate::routines::Cadence::Weekdays{hour:i64::from(*hour),minute:i64::from(*minute)},
        Cadence::Weekly{weekday,hour,minute}=>crate::routines::Cadence::Weekly{weekday:i64::from(*weekday),hour:i64::from(*hour),minute:i64::from(*minute)},
        Cadence::Cron{expr}=>crate::routines::Cadence::Cron{expr:expr.clone()},
        Cadence::Once{at}=>crate::routines::Cadence::Once{at:*at},
    }
}
fn routine_input(proposal:&Proposal,enabled:bool)->crate::routines::RoutineInput{
    crate::routines::RoutineInput{id:None,name:proposal.name.clone(),prompt:proposal.prompt.clone(),harness_id:proposal.harness_id.clone(),workspace_id:proposal.workspace_id.clone(),cadence:save_cadence(&proposal.cadence),precheck:String::new(),timezone:String::new(),until:None,max_runs:None,grace_minutes:0,hook:None,bot_id:proposal.bot_id.clone(),room_id:proposal.room_id.clone(),enabled}
}

impl Proposals {
    pub fn new(state_dir:&Path,board:Arc<crate::boards::Board>)->Self{
        let store=Store::open(Some(state_dir.join("orchestration/routine-proposals.json")),now());
        Self{store:Arc::new(Mutex::new(store)),board,state_dir:state_dir.to_path_buf(),wake:Arc::new(Notify::new()),refusals:Arc::new(Mutex::new(HashMap::new()))}
    }
    fn owns(proposal:&Proposal,chat:&Chat)->bool{proposal.chat_id==chat.chat_id||(proposal.session_id.is_some()&&proposal.session_id==chat.session_id())}
    async fn refuse(&self,chat:&Arc<Chat>,request_id:&str,proposal:&Proposal,reason:String){
        let mut refusals=self.refusals.lock().await;
        if refusals.len()>=32{if let Some(key)=refusals.keys().next().cloned(){refusals.remove(&key);}}
        refusals.insert(proposal.id.clone(),reason.clone());
        drop(refusals);
        self.store.lock().await.decline(&proposal.id,now());
        chat.settle_orchestration_request(request_id,&format!("Not added: {reason}"));
        self.wake.notify_waiters();
    }
    pub async fn propose(&self,chat:Arc<Chat>,arguments:Value)->Result<awui_orchestrate::tools::ToolOutput,OrchestrationError>{
        let name=arguments.get("name").and_then(Value::as_str).unwrap_or("").trim();
        let prompt=arguments.get("prompt").and_then(Value::as_str).unwrap_or("").trim();
        if !(1..=80).contains(&name.chars().count())||!(1..=4000).contains(&prompt.chars().count()){return Err(error("invalid_request","name must contain 1-80 characters and prompt 1-4000 characters"))}
        let requested_bot=arguments.get("botId").and_then(Value::as_str).map(str::to_string);
        let requested_room=arguments.get("roomId").and_then(Value::as_str).map(str::to_string);
        if requested_bot.is_some()&&requested_room.is_some(){return Err(error("invalid_request","Name either a bot or a room, not both"))}
        if secret(&format!("{name}\n{prompt}")){return Err(error("secret_refused",awui_orchestrate::propose::SECRET_REFUSAL))}
        let own=chat.bot_identity().map(|(id,name,harness)|crate::boards::BotRecord{id,name,harness_id:harness,model:None,thinking_level:None,instructions:String::new(),role:String::new(),accent:None,permission_mode:None,dispatcher:false,preferred_bot_ids:Vec::new(),max_cost:None,max_invocations:None,memory_enabled:true,auto_accept_worklog:false,tone:"plain".into(),agent:Default::default(),revision:1,created_at:now(),updated_at:now()});
        let (bot_id,mut harness)= (own.clone().map(|bot|bot.id),chat.harness_id.clone());
        let mut workspace=chat.workspace.id.clone();
        let mut room_id=None;
        if requested_bot.is_some()&&own.is_none(){return Err(error("not_your_bot","This chat has no bot, so a routine cannot run as one; name no bot"))}
        if requested_bot.is_some()&&requested_bot.as_deref()!=own.as_ref().map(|bot|bot.id.as_str()){return Err(error("not_your_bot","A routine runs as this chat's own bot, never another bot"))}
        if let Some(bot)=&own{harness=bot.harness_id.clone();}
        if let Some(room)=requested_room.as_deref(){
            let room=self.board.room(room).ok_or_else(||error("no_room","No such room"))?;
            if room.archived{return Err(error("no_room","No such room"))}
            workspace=room.workspace_id;room_id=Some(room.id);
        }
        let cadence=cadence(arguments.get("schedule").unwrap_or(&Value::Null))?;
        let id=awui_harness::chats::uuid_v4().replace('-',"")[..16].to_string();
        let proposal=Proposal{id,name:name.into(),prompt:prompt.into(),cadence,bot_id,room_id,harness_id:harness,workspace_id:workspace,chat_id:chat.chat_id.clone(),session_id:chat.session_id(),created_at:now(),state:State::Pending,routine_id:None,routine_enabled:None,answered_at:None};
        // Check the real scheduler before the card promises a routine that cannot run.
        if let Some(reason)=crate::routines::cadence_problem(&save_cadence(&proposal.cadence),now(),"") {return Err(error("invalid_request",reason))}
        // The answer endpoint is the only saver; a proposal stores no routine.
        {self.store.lock().await}.add(proposal.clone())?;
        let card=awui_orchestrate::propose::card(&proposal,own.as_ref().map(|bot|bot.name.as_str()));
        chat.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(awui_harness::types::InteractionRequest{id:card["id"].as_str().unwrap_or_default().into(),kind:"select".into(),title:card["title"].as_str().unwrap_or_default().into(),message:card["message"].as_str().map(str::to_string),options:card["options"].as_array().map(|options|options.iter().filter_map(Value::as_str).map(str::to_string).collect()),option_details:None,secret:None,created_at:now()}));
        let wait=arguments.get("waitMs").and_then(Value::as_u64).unwrap_or(300_000).min(300_000);
        let _=tokio::time::timeout(std::time::Duration::from_millis(wait),self.wake.notified()).await;
        let settled=self.store.lock().await.get(&proposal.id).cloned().unwrap_or(proposal.clone());
        if matches!(settled.state,State::Pending|State::Creating){return Ok(awui_orchestrate::tools::ToolOutput{text:format!("Still waiting for the person to answer the routine card (“{name}”). Ask again later, or the person answers the card on this chat."),data:json!({"proposalId":proposal.id,"state":"pending","name":name,"cadence":proposal.cadence}),truncated:false})}
        if settled.state==State::Created{
            let enabled=settled.routine_enabled==Some(true);
            return Ok(awui_orchestrate::tools::ToolOutput{text:format!("The person accepted the routine (“{}”, {}): it is in the Routines dialog, {}.",settled.name,awui_orchestrate::propose::cadence_label(&settled.cadence),if enabled{"switched on"}else{"switched off until they turn it on"}),data:json!({"proposalId":settled.id,"routineId":settled.routine_id,"enabled":enabled,"state":settled.state,"name":settled.name,"cadence":settled.cadence}),truncated:false})
        }
        let reason=self.refusals.lock().await.remove(&proposal.id);
        if let Some(reason)=reason{return Ok(awui_orchestrate::tools::ToolOutput{text:format!("Not added: {reason}"),data:json!({"proposalId":proposal.id,"state":settled.state,"name":settled.name,"cadence":settled.cadence}),truncated:false})}
        Ok(awui_orchestrate::tools::ToolOutput{text:format!("The person declined the routine (“{name}”); nothing was created."),data:json!({"proposalId":proposal.id,"state":settled.state,"name":settled.name,"cadence":settled.cadence}),truncated:false})
    }
    pub async fn answer(&self,chat:Arc<Chat>,request_id:&str,answer:&Value)->bool{
        if !request_id.starts_with("rtn-") || !chat.pending_requests().iter().any(|request|request["id"]==request_id){return false}
        let edit=request_id.ends_with("-edit");
        let pending=chat.pending_requests();
        let owned_request=pending.iter().find(|request|request["id"]==request_id);
        if !matches!(answer["kind"].as_str(),Some("select")|Some("input")|Some("cancel")) {return false}
        if owned_request.is_none(){return false}
        let id=if edit{&request_id[4..request_id.len()-5]}else{&request_id[4..]};
        let Some(proposal)=self.store.lock().await.get(id).cloned()else{return true};
        if proposal.state!=State::Pending {return false}
        if !Self::owns(&proposal,&chat){let _=chat.answer(request_id,json!({"kind":"cancel"}),None);return true}
        if !edit&&answer["kind"]=="select"&&answer["value"]=="Edit"{
            chat.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(awui_harness::types::InteractionRequest{id:format!("{request_id}-edit"),kind:"input".into(),title:"Edit the routine's prompt".into(),message:Some(proposal.prompt.clone()),options:None,option_details:None,secret:None,created_at:now()}));
            return true
        }
        if !self.store.lock().await.claim(id){let _=chat.answer(request_id,json!({"kind":"cancel"}),None);chat.settle_orchestration_request(request_id,"Cancelled");return true}
        if edit&&answer["kind"]!="input"{self.refuse(&chat,request_id,&proposal,"that edit did not arrive as text".into()).await;return true}
        let text=if edit{answer.get("value").and_then(Value::as_str).unwrap_or("").trim().to_string()}else{proposal.prompt.clone()};
        if text.is_empty(){self.refuse(&chat,request_id,&proposal,"that prompt was empty".into()).await;return true}
        if secret(&text){self.refuse(&chat,request_id,&proposal,awui_orchestrate::propose::SECRET_REFUSAL.into()).await;return true}
        let choice=answer.get("value").and_then(Value::as_str);
        let turn_on=choice==Some("Accept and turn on");
        if !edit&&!matches!(choice,Some("Accept")|Some("Accept and turn on")){
            self.store.lock().await.decline(id,now());
            chat.settle_orchestration_request(request_id,"Declined");
            self.wake.notify_waiters();return true
        }
        match crate::routines::Routines::open(&self.state_dir).save(routine_input(&Proposal{prompt:text, ..proposal.clone()},turn_on),now()).await {
            Ok(routine)=>{
                self.store.lock().await.created(id,&routine.id,turn_on,now());
                chat.settle_orchestration_request(request_id,if turn_on{"Added and turned on"}else{"Added, switched off"});
                self.wake.notify_waiters();
            },
            Err(reason)=>self.refuse(&chat,request_id,&proposal,reason).await,
        }
        true
    }
    pub async fn restore(&self,chat:&Arc<Chat>){
        let pending=self.store.lock().await.pending_for(&chat.chat_id,chat.session_id().as_deref()).into_iter().cloned().collect::<Vec<_>>();
        for proposal in pending{
            if chat.pending_requests().iter().any(|request|request["id"]==format!("rtn-{}",proposal.id)){continue}
            let card=awui_orchestrate::propose::card(&proposal,chat.bot_identity().map(|(_,name,_)|name).as_deref());
            chat.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(awui_harness::types::InteractionRequest{id:card["id"].as_str().unwrap_or_default().into(),kind:"select".into(),title:card["title"].as_str().unwrap_or_default().into(),message:card["message"].as_str().map(str::to_string),options:card["options"].as_array().map(|options|options.iter().filter_map(Value::as_str).map(str::to_string).collect()),option_details:None,secret:None,created_at:proposal.created_at}));
        }
    }
}
