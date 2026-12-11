//! The leader's `ChatHost` over a linked computer. The target remains the only session writer.
//! A closed RPC connection is not a settled child: the watch reconnects and reconciles through
//! `task.attach` and bounded native-session history, so completion wakes the parent once.
use std::{collections::HashMap, sync::{Arc, RwLock}, time::Duration};
use awui_link::{protocol::*, rpc::RpcError};
use awui_orchestrate::{
    lifecycle::{ChatHost, ChildHandle, ChildLaunch, ChildSettled, ChildChatId, HostFuture, OrchestrationError, RemoteHost},
    results::{ChildItem, ChildItemKind},
    types::{ChatId, HarnessId, SessionId, TaskComputer},
};
use serde_json::Value;
use tokio::sync::{Mutex as AsyncMutex, watch};
use super::Computers;

struct RemoteTask {
    data: TaskComputer,
    session_id: String,
    isolated: Option<awui_orchestrate::WorktreeIsolation>,
    brief: String,
    settled: watch::Sender<Option<ChildSettled>>,
    last_seq: u64,
    watching: bool,
}

#[derive(Clone)]
pub struct RemoteChatHost {
    computers: Arc<Computers>,
    computer: String,
    on_settled: Arc<dyn Fn(ChatId,ChildSettled)+Send+Sync>,
    tasks: Arc<RwLock<HashMap<String, Arc<AsyncMutex<RemoteTask>>>>>,
    identities: Arc<RwLock<HashMap<String,TaskComputer>>>,
}

impl RemoteChatHost {
    pub fn new(computers:Arc<Computers>,computer:String)->Self { Self { computers,computer,on_settled:std::sync::Arc::new(|_,_|{}),tasks:Default::default(),identities:Default::default() } }
    pub fn with_settlement(computers:Arc<Computers>,computer:String,on_settled:Arc<dyn Fn(ChatId,ChildSettled)+Send+Sync>)->Self {Self {computers,computer,on_settled,tasks:Default::default(),identities:Default::default()}}
    fn notify_settled(&self,child:&str,tx:&watch::Sender<Option<ChildSettled>>,outcome:ChildSettled){
        let _=tx.send(Some(outcome));
        if let Ok(chat)=ChatId::parse(child) {(self.on_settled)(chat,outcome);}
    }
    fn isolate(value:Option<WorktreeIsolation>)->Option<awui_orchestrate::WorktreeIsolation> {
        value.map(|tree|awui_orchestrate::WorktreeIsolation{worktree_id:tree.worktree_id,branch:tree.branch,fork:tree.fork})
    }
    fn get(&self,child:&ChatId)->Result<Arc<AsyncMutex<RemoteTask>>,OrchestrationError> {
        self.tasks.read().unwrap_or_else(|error|error.into_inner()).get(child.as_str()).cloned().ok_or_else(||OrchestrationError::new("unknown_remote_task",format!("No linked task for {child}")))
    }
    fn insert(&self,proxy:String,task:RemoteTask) {
        self.identities.write().unwrap_or_else(|error|error.into_inner()).insert(proxy.clone(),task.data.clone());
        self.tasks.write().unwrap_or_else(|error|error.into_inner()).insert(proxy,Arc::new(AsyncMutex::new(task)));
    }
    fn identity(&self,child:&ChatId)->Option<TaskComputer>{self.identities.read().unwrap_or_else(|error|error.into_inner()).get(child.as_str()).cloned()}
    fn remote_task_id(&self,child:&ChatId)->Option<String>{self.identity(child).and_then(|task|task.remote_task)}
    async fn call<P:serde::Serialize,R:serde::de::DeserializeOwned>(&self,method:LinkMethod,params:&P)->Result<R,OrchestrationError> {
        if !self.computers.manager.is_online(&self.computer) {return Err(OrchestrationError::new("computer_offline",format!("{} is offline",self.name())))}
        match self.computers.call::<P,R>(&self.computer,method,params).await {
            Ok(reply)=>Ok(reply),
            Err(error)=>{
                let message=error.message();
                let (code,detail)=message.split_once(": ").unwrap_or(("link_call_failed",message));
                Err(OrchestrationError::new(code,detail))
            }
        }
    }
    pub async fn target_info(&self)->Result<LinkInfo,OrchestrationError>{self.call(LinkMethod::LinkInfo,&EmptyRequest{}).await}
    async fn history(&self,session:&str)->Result<Vec<ChildItem>,OrchestrationError> {
        let reply:SessionHistoryResponse=self.call(LinkMethod::SessionHistory,&SessionHistoryRequest{session_id:session.into(),tail:true,head_chars:None,tail_chars:None}).await?;
        Ok(reply.history.items.into_iter().filter_map(child_item).collect())
    }
    async fn send_command(&self,session:String,text:String)->Result<(),OrchestrationError> {
        let key=awui_harness::chats::uuid_v4();
        self.call::<_,SessionCommandResponse>(LinkMethod::SessionCommand,&SessionCommandRequest{remote_chat_id:session,command:SessionCommand::Send{text,images:Vec::new(),mode:SendMode::Normal},idempotency_key:format!("cmd-{key}")}).await?;
        Ok(())
    }
    fn watch_task(&self,proxy:&str) {
        let Some(task)=self.tasks.read().unwrap_or_else(|error|error.into_inner()).get(proxy).cloned() else{return};
        let first_watch=match task.try_lock() {
            Ok(mut task)=>{if task.watching {false}else{task.watching=true;true}},
            Err(_)=>true,
        };
        if !first_watch {return;}
        let host=self.clone(); let proxy=proxy.to_string();
        tokio::spawn(async move {
            loop {
                let (task_id,session,tx,after,brief) = {
                    let task=task.lock().await;
                    (task.data.remote_task.clone().unwrap_or_default(),task.session_id.clone(),task.settled.clone(),task.last_seq,task.brief.clone())
                };
                let result=host.attach_and_follow(&proxy,&task_id,&session,after,task.clone()).await;
                if result { break; }
                task.lock().await.watching=false;
                let history=host.call::<_,SessionHistoryResponse>(LinkMethod::SessionHistory,&SessionHistoryRequest{session_id:session.clone(),tail:true,head_chars:None,tail_chars:None}).await;
                if let Ok(history)=history {
                    if let Some(outcome)=settled(history.snapshot.status.as_str()) {host.notify_settled(&proxy,&tx,outcome);break;}
                }
                if !brief.is_empty() { let _=host.send_command(session,brief).await; }
                tokio::time::sleep(Duration::from_millis(150)).await;
            }
        });
    }
    async fn attach_and_follow(&self,proxy:&str,task_id:&str,session:&str,after:u64,record:Arc<AsyncMutex<RemoteTask>>)->bool {
        let tx=record.lock().await.settled.clone();
        let Some(rpc)=self.computers.manager.connection(&self.computer) else{return false};
        let stream=format!("task:{}:{proxy}",self.computers.local_fingerprint());
        let mut receiver=rpc.subscribe(&stream);
        let _guard=match rpc.open_stream(stream.clone()) {Ok(guard)=>guard,Err(_)=>return false};
        match rpc.request_typed::<_,TaskAttachResponse>(LinkMethod::TaskAttach,&TaskAttachRequest{remote_task_id:task_id.into(),after_seq:Some(after),stream:Some(stream.clone())}).await {
            Ok(reply) => {
                if let Some(outcome)=settled(reply.snapshot.status.as_str()) {self.notify_settled(proxy,&tx,outcome);return true;}
                drop(reply);
            },
            Err(RpcError::Link(error)) if matches!(error.code,ErrorCode::Cancelled|ErrorCode::Timeout|ErrorCode::Busy|ErrorCode::Conflict) => return false,
            Err(_)=>return false,
        }
        let mut closed=rpc.subscribe_closed();
        loop {
            tokio::select! {
                _=closed.changed()=>return false,
                event=receiver.recv()=>match event {
                    None=>return false,
                                        Some((seq,event))=>{
                        {let mut task=record.lock().await;if seq>task.last_seq {task.last_seq=seq;}}
                        let payload=event.get("event").and_then(Value::as_object).map(|_|event.get("event").cloned().unwrap_or(event.clone())).unwrap_or(event);
                        let status=payload.get("status").or_else(||payload.get("snapshot").and_then(|snapshot|snapshot.get("status"))).or_else(||payload.get("event").and_then(|event|event.get("status"))).and_then(Value::as_str);
                        if let Some(outcome)=status.and_then(settled) {self.notify_settled(proxy,&tx,outcome);return true;}
                    }
                }
            }
        }
    }
    pub async fn remote_task_decision(&self,child:&ChatId,input:awui_link::protocol::TaskDecisionRequest)->Result<awui_link::protocol::TaskDecisionResponse,OrchestrationError>{
        let task=self.get(child)?.lock().await.data.remote_task.clone().unwrap_or_default();self.call(LinkMethod::TaskDecision,&awui_link::protocol::TaskDecisionRequest{remote_task_id:task,..input}).await
    }
}
impl RemoteHost for RemoteChatHost {
    fn matches_name(&self,name:&str)->bool {self.computer.eq_ignore_ascii_case(name)||self.name().eq_ignore_ascii_case(name)||(name.len()>=6&&self.computer.starts_with(&name.to_ascii_lowercase()))}
    fn name(&self)->String {self.computers.local_record(&self.computer).map(|record|record.name).unwrap_or_else(||self.computer.clone())}
    fn owns(&self,child:&ChatId)->bool {self.tasks.read().unwrap_or_else(|error|error.into_inner()).contains_key(child.as_str())}
    fn computer_id(&self,child:&ChatId)->Option<String>{self.owns(child).then(||self.computer.clone())}
    fn computer_name(&self,child:&ChatId)->Option<String>{self.owns(child).then(||self.name())}
    fn remote_task(&self,child:&ChatId)->Option<String>{self.remote_task_id(child)}
    fn supports_read_only_open(&self,_harness:&HarnessId)->bool {false}
    fn activity_text(&self)->Option<String>{
        if self.computers.manager.is_online(&self.computer) {None} else {Some(format!("Waiting for {}",self.name()))}
    }
    fn spawn(&self,launch:ChildLaunch)->HostFuture<'_,ChildHandle> {ChatHost::spawn(self,launch)}
    fn send(&self,child:&ChatId,prompt:&str)->HostFuture<'_,()> {ChatHost::send(self,child,prompt)}
    fn interrupt(&self,child:&ChatId)->HostFuture<'_,()> {ChatHost::interrupt(self,child)}
    fn items(&self,child:&ChatId)->HostFuture<'_,Vec<ChildItem>> {ChatHost::items(self,child)}
    fn settled_status(&self,child:&ChatId)->Option<ChildSettled> {ChatHost::settled_status(self,child)}
    fn subscribe_settled(&self,child:&ChatId)->HostFuture<'_,watch::Receiver<Option<ChildSettled>>> {ChatHost::subscribe_settled(self,child)}
}
impl ChatHost for RemoteChatHost {
    fn supports_read_only_open(&self,harness:&HarnessId)->bool {RemoteHost::supports_read_only_open(self,harness)}
    fn spawn(&self,launch:ChildLaunch)->HostFuture<'_,ChildHandle> {
        Box::pin(async move {
            let request=TaskOpenRequest{
                routing:TaskRouting{computer:None,folder:launch.target_folder.clone()},
                launch:TaskLaunch{harness_id:launch.harness_id.to_string(),workspace_path:launch.workspace_path.clone(),model:launch.model.clone(),thinking_level:launch.thinking_level.clone(),role:launch.role.clone(),isolation:match launch.isolation{awui_orchestrate::Isolation::None=>TaskIsolation::None,awui_orchestrate::Isolation::Worktree=>TaskIsolation::Worktree},read_only:launch.read_only,write_scope:launch.write_scope.clone()},
                brief:launch.remote_brief.clone(),client_request_id:launch.client_request_id.clone().map(|id|id.to_string()).unwrap_or_else(||awui_harness::chats::uuid_v4()),remaining_depth:launch.remaining_depth,parent_title:launch.parent_chat_id.title.clone(),
            };
            let response:TaskOpenResponse=self.call(LinkMethod::TaskOpen,&request).await?;
            let session_id=response.session_id.clone().ok_or_else(||OrchestrationError::new("invalid_response","The target returned no native session"))?;
            let resolved_folder=response.attach.snapshot.extra.get("workspace").and_then(|workspace|workspace.get("path")).and_then(Value::as_str).map(str::to_string).or_else(||response.config.get("workspacePath").and_then(Value::as_str).map(str::to_string)).or_else(||Some(launch.workspace_path.clone()));
            let proxy=super::remote_chats::proxy_id(&self.computer,&session_id);
            self.tasks.write().unwrap_or_else(|error|error.into_inner()).remove(&proxy);
            self.insert(proxy.clone(),RemoteTask{data:TaskComputer{id:self.computer.clone(),name:self.name(),folder:resolved_folder,remote_task:Some(response.remote_task_id.clone()),link_origin:None},session_id:session_id.clone(),isolated:Self::isolate(response.isolated.clone()),brief:String::new(),settled:watch::channel(None).0,last_seq:response.attach.seq,watching:false});
            let task=self.get(&ChatId::parse(&proxy).expect("generated proxy id"))?;
            task.lock().await.brief=String::new();
            self.watch_task(&proxy);
            Ok(ChildHandle{chat_id:ChatId::parse(&proxy).expect("proxy id"),initial_send:false,isolated:Self::isolate(response.isolated),session_id:Some(SessionId::parse(format!("@{}/{session_id}",super::short_id(&self.computer))).expect("session id")),computer_id:Some(self.computer.clone()),computer_name:Some(self.name()),remote_task_id:Some(response.remote_task_id),harness_id:None})
        })
    }
    fn send(&self,child:&ChildChatId,prompt:&str)->HostFuture<'_,()> {
        let child=child.clone();let prompt=prompt.to_string();
        Box::pin(async move {
            let session=self.get(&child)?.lock().await.session_id.clone();
            self.send_command(session,prompt).await
        })
    }
    fn interrupt(&self,child:&ChildChatId)->HostFuture<'_,()> {
        let child=child.clone();
        Box::pin(async move {let task=self.get(&child)?;let id=task.lock().await.data.remote_task.clone().unwrap_or_default();self.call::<_,EmptyResponse>(LinkMethod::TaskCancel,&TaskCancelRequest{remote_task_id:id}).await?;let _=task.lock().await.settled.send(Some(ChildSettled::Closed));Ok(())})
    }
    fn items(&self,child:&ChildChatId)->HostFuture<'_,Vec<ChildItem>> {
        let child=child.clone();
        Box::pin(async move {let session=self.get(&child)?.lock().await.session_id.clone();self.history(&session).await})
    }
    fn settled_status(&self,child:&ChildChatId)->Option<ChildSettled> {
        self.tasks.read().unwrap_or_else(|error|error.into_inner()).get(child.as_str()).and_then(|task|task.try_lock().ok().and_then(|task|task.settled.borrow().to_owned()))
    }
    fn subscribe_settled(&self,child:&ChildChatId)->HostFuture<'_,watch::Receiver<Option<ChildSettled>>> {
        let child=child.clone();
        let record=self.get(&child);
        Box::pin(async move {
            let task=record?;let receiver=task.lock().await.settled.subscribe();self.watch_task(child.as_str());Ok(receiver)
        })
    }
}
fn child_item(value:Value)->Option<ChildItem>{
    let kind=match value.get("kind").and_then(Value::as_str)? {"user"=>ChildItemKind::User,"assistant"=>ChildItemKind::Assistant,"tool"=>ChildItemKind::Tool,"notice"=>ChildItemKind::Notice,"request"=>ChildItemKind::Request,_=>return None};
    Some(ChildItem{kind,text:value.get("text").or_else(||value.get("output")).and_then(Value::as_str).unwrap_or("").into(),error:value.get("error").and_then(Value::as_str).map(str::to_string)})
}
fn settled(status:&str)->Option<ChildSettled>{match status {"idle"=>Some(ChildSettled::Done),"error"|"disposed"=>Some(ChildSettled::Failed),_=>None}}
