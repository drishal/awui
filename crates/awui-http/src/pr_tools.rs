//! Bounded PR and CI tools for the calling chat's own project. Git and GitHub output is read as
//! evidence, not instructions. The server owns gh paths and watch identity; models supply no paths.
use std::{collections::HashMap,path::Path,sync::Arc};
use tokio::sync::{Mutex,Notify};
use awui_core::{github::Runner,workspaces::WorkspaceInfo};
use awui_harness::chats::Chat;
use awui_orchestrate::{lifecycle::OrchestrationError,tools::ToolOutput,limits::PrTools};
use serde_json::{Value,json};

#[derive(Clone)]
pub struct PrOperationTools {
    runner:Runner,
    watches: Arc<awui_core::pr_watches::PrWatches>,
    settings:Arc<dyn Fn()->PrTools+Send+Sync>,
    answers:Arc<Mutex<HashMap<String,Value>>>,
    wake:Arc<Notify>,
    resumed:Arc<dyn Fn()+Send+Sync>,
}
fn error(code:&str,message:impl Into<String>)->OrchestrationError{OrchestrationError::new(code,message.into())}

impl PrOperationTools {
    pub fn new(runner:&Runner,auto:Arc<dyn Fn()->PrTools+Send+Sync>,watches:Arc<awui_core::pr_watches::PrWatches>,wake:Arc<dyn Fn()+Send+Sync>)->Self {
        Self {runner:runner.clone(),watches,settings:auto,resumed:wake,answers:Arc::new(Mutex::new(HashMap::new())),wake:Arc::new(Notify::new())}
    }
    fn resolve_number(arguments:&Value)->Option<u32> {
        let value=arguments.get("pr")?;
        if value.is_null(){return None}
        value.as_u64().and_then(|pr|u32::try_from(pr).ok()).filter(|pr|*pr>0)
    }
    async fn read(&self,workspace:&WorkspaceInfo,args:&Value)->Result<awui_orchestrate::pr::PrRead,OrchestrationError>{
        let number=Self::resolve_number(args);
        if args.get("pr").is_some_and(|value|!value.is_null())&&number.is_none(){return Err(error("invalid_request","pr must be a positive integer"))}
        let fields="url,title,state,isDraft,baseRefName,headRefName,headRefOid";
        let num=number.map(|number|number.to_string());
        let args=match num.as_deref(){Some(num)=>vec!["pr","view",num,"--json",fields],None=>vec!["pr","view","--json",fields]};
        let detail=self.runner.gh(Path::new(&workspace.path),&args).await.map_err(|_|error("no_pr",number.map_or("The current branch has no pull request".to_string(),|number|format!("No pull request #{number}"))))?;
        let detail=awui_orchestrate::pr::detail(&detail,number).ok_or_else(||error("no_pr",number.map_or("The current branch has no pull request".to_string(),|number|format!("No pull request #{number}"))))?;
        let number=detail.number;let number=number.to_string();
        let checks=self.runner.gh(Path::new(&workspace.path),&["pr","checks",&number,"--json","name,state,link,bucket"]).await.unwrap_or_else(|_|"[]".into());
        let checks=awui_core::github::parse_checks(&checks).into_iter().map(|check|awui_orchestrate::pr::Check{name:check.name,state:check.state,link:check.link}).collect();
        Ok(awui_orchestrate::pr::read(detail,checks))
    }
    async fn card(&self,chat:Arc<Chat>,title:&str,message:String)->Result<bool,OrchestrationError>{
        if (self.settings)()==PrTools::Auto{return Ok(true)}
        let message=awui_orchestrate::pr::prefix_utf16(&message,2000).to_string();
        let id=format!("dc-pr-{}",awui_harness::chats::uuid_v4().replace('-',"")[..16].to_string());
        let id=id.to_string();self.answers.lock().await.insert(id.clone(),Value::Null);
        chat.publish_orchestration_event(awui_harness::types::HarnessEvent::Request(awui_harness::types::InteractionRequest{id:id.clone(),kind:"confirm".into(),title:title.into(),message:Some(message),options:None,option_details:None,secret:None,created_at:now_ms()}));
        let _=tokio::time::timeout(std::time::Duration::from_millis(300_000),self.wake.notified()).await;
        let response=self.answers.lock().await.remove(&id).unwrap_or(Value::Null);
        if response.is_null(){let _=chat.answer_local(&id,json!({"kind":"confirm","confirmed":false}),None);}
        Ok(response.get("kind")==Some(&Value::String("confirm".into()))&&response.get("confirmed")==Some(&Value::Bool(true)))
    }
    pub async fn answer(&self,chat:&Chat,id:&str,answer:&Value)->bool{
        if !self.answers.lock().await.contains_key(id){return false}
        let owned=chat.pending_requests().iter().any(|request|request["id"]==id);
        if !owned{return false}
        // Looked up again under this lock: the waiting call can time out and take its slot between the two locks.
        match self.answers.lock().await.get_mut(id){Some(slot)=>*slot=answer.clone(),None=>return false}
        self.wake.notify_waiters();true
    }
    pub async fn call(&self,chat:Arc<Chat>,name:&str,args:Value)->Result<ToolOutput,OrchestrationError>{
        if name=="ci_rerun"{return self.rerun(chat,args).await}
        if name=="pr_create"{return self.create(chat,args).await}
        match name{
            "pr_read"|"pr_watch"=>{
                let read=self.read(&chat.workspace,&args).await?;
                let text=awui_orchestrate::pr::text(&read);
                if name=="pr_watch"{
                    let snapshot=awui_core::pr_watches::read_pr_snapshot(&self.runner,&chat.workspace,&read.pull_request.url).await.map_err(|problem|error("github_failed",problem.message))?;
                    let watch=self.watches.add(&chat.workspace,&chat.harness_id,chat.session_id().as_deref(),snapshot).await.map_err(|problem|error(problem.code,problem.message))?;
                    (self.resumed)();
                    return Ok(ToolOutput{text:format!("Watching {} — this chat is told when its state or checks change. pr_unwatch stops it.",watch.url),data:json!({"url":watch.url,"title":watch.title,"state":watch.last_snapshot.state,"isDraft":watch.last_snapshot.is_draft,"deliveredCount":watch.delivered_count}),truncated:false})
                }
                Ok(ToolOutput{text, data:serde_json::to_value(read).unwrap_or(Value::Null),truncated:false})
            },
            "pr_unwatch"=>{
                let session=chat.session_id().ok_or_else(||error("no_session","This chat needs a harness session before its watches can be named"))?;
                let url=match args.get("url"){None|Some(Value::Null)=>self.watches.list(Some(&session)).last().map(|watch|watch.url.clone()),Some(value)=>value.as_str().map(str::to_string)};
                let Some(url)=url else{return Err(error("no_watch","This chat holds no PR watch"))};
                if !self.watches.remove(&session,&url).await.map_err(|problem|error("internal",problem.message))?{return Err(error("no_watch","This chat does not watch that pull request"))}
                Ok(ToolOutput{text:format!("Stopped watching {url}"),data:json!({"url":url}),truncated:false})
            },
            "ci_logs"=>{
                let read=self.read(&chat.workspace,&args).await?;let check=args.get("check").and_then(Value::as_str);
                let check=awui_orchestrate::pr::selected(&read,check).map_err(|message|error("no_failure",message))?;
                let name=check.name.clone();
                let text=match awui_orchestrate::pr::run_id(check.link.as_deref()){Some(id)=>self.runner.run_log(&chat.workspace,id).await.map(|text|awui_orchestrate::pr::clip_log(&text)).map_err(|_|error("github_failed","Could not read this check's failing log"))?,None=>format!("The failing check \"{name}\" has no downloadable run log; inspect its checks locally.")};
                Ok(ToolOutput{text:format!("{name}: {text}"),data:json!({"pr":read.pull_request.number,"check":name,"log":text}),truncated:false})
            },
            _=>Err(error("unknown_tool",format!("No such tool: {name}"))),
        }
    }
    async fn create(&self,chat:Arc<Chat>,args:Value)->Result<ToolOutput,OrchestrationError>{
        let base=args.get("base").and_then(Value::as_str).unwrap_or("").to_string();let title=args.get("title").and_then(Value::as_str).unwrap_or("").to_string();let body=args.get("body").and_then(Value::as_str).unwrap_or("").to_string();let draft=args.get("draft").and_then(Value::as_bool)!=Some(false);
        if base.is_empty()||title.is_empty(){return Err(error("invalid_request","A PR needs a base and title"))}
        // Refuse oversized arguments before showing consent UI. Runner::create repeats this guard at the write boundary.
        if args.as_object().is_none_or(|object|object.keys().any(|key|!matches!(key.as_str(),"base"|"title"|"body"|"draft")))||title.encode_utf16().count()>200||body.encode_utf16().count()>20_000{return Err(error("invalid_request","A PR accepts only base, title, body and draft, with a title up to 200 and a description up to 20,000 UTF-16 units"))}
        let approved=self.card(chat.clone(),"Create the pull request?",format!("Push this chat's current branch and open a {} PR against \"{base}\".\n\nTitle: {title}\n\n{}",if draft{"draft"}else{"ready-for-review"},if body.is_empty(){"No description.".into()}else{format!("Description:\n{body}")})).await?;
        if !approved{return declined()}
        self.runner.push(&chat.workspace).await.map_err(|problem|error(problem.code,problem.message))?;
        let created=self.runner.create(&chat.workspace,&base,&title,&body,draft).await.map_err(|problem|error(problem.code,problem.message))?;
        Ok(ToolOutput{text:format!("Created {}{}. A person opens or merges it; there is no merge tool.",created.url,if draft{" (draft)"}else{""}),data:json!({"url":created.url,"title":created.title,"base":created.base,"draft":draft}),truncated:false})
    }
    async fn rerun(&self,chat:Arc<Chat>,args:Value)->Result<ToolOutput,OrchestrationError>{
        let read=self.read(&chat.workspace,&args).await?;
        let selected=awui_orchestrate::pr::rerun(&read,args.get("check").and_then(Value::as_str)).map_err(|message|error("no_failure",message))?;
        let names=selected.iter().map(|check|check.name.clone()).collect::<Vec<_>>();
        let approved=self.card(chat.clone(),"Re-run the failed checks?",format!("GitHub re-runs {} on #{}.\n\n{}",names.join(", "),read.pull_request.number,read.pull_request.url)).await?;
        if !approved{return declined()}
        let mut lines=Vec::new();
        for check in selected {if let Some(id)=awui_orchestrate::pr::run_id(check.link.as_deref()){
            self.runner.gh(Path::new(&chat.workspace.path),&["run","rerun",id,"--failed"]).await.map_err(|_|error("github_failed",format!("Could not re-run {}",check.name)))?;
            lines.push(format!("{}: re-run started",check.name));
        }else{lines.push(format!("{}: no downloadable run to re-run",check.name))}}
        Ok(ToolOutput{text:format!("Re-run requested on #{}:\n{}",read.pull_request.number,lines.join("\n")),data:json!({"pr":read.pull_request.number,"reruns":lines}),truncated:false})
    }
}
fn declined()->Result<ToolOutput,OrchestrationError>{Ok(ToolOutput{text:"The person declined; nothing was pushed or re-run.".into(),data:json!({"state":"declined"}),truncated:false})}
fn now_ms()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0,|time|time.as_millis()as i64)}
