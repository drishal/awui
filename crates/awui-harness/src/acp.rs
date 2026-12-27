//! One Agent Client Protocol adapter, shared by configured agents and specialized ACP apps.
//! Initialize answers capabilities and auth; session setup chooses load/resume/new; updates
//! fold through `acp_updates` so replay and live traffic agree. The agent owns session storage.
use std::collections::{BTreeSet,HashMap};
use std::path::{Path,PathBuf};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}};
use serde_json::{Value,json};
use tokio::sync::{Notify,mpsc::{UnboundedSender,UnboundedReceiver}};
use crate::acp_updates::{self,AcpFold,SubagentBook};
use crate::jsonrpc::{Client,In};
use crate::types::*;

pub(crate) fn extension_file(name:&str)->PathBuf{Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions").join(name)}
fn now()->i64{crate::chats::now_ms()}
fn text(value:Option<&Value>)->&str{value.and_then(Value::as_str).unwrap_or("")}
fn one(value:&str,max:usize)->String{value.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()}
fn cap_of(value:Option<&Value>,name:&str)->bool{value.and_then(|v|v.get(name)).is_some_and(|value|!value.is_null()&&value!=&Value::Bool(false))}

#[derive(Debug,Clone,Default,PartialEq)]
/// The initialize answer, kept without the agent's private environment or session files.
pub struct AcpProbe{pub agent_name:Option<String>,pub version:Option<String>,pub protocol_version:Option<f64>,pub load_session:bool,pub resume_session:bool,pub list_sessions:bool,pub image:bool,pub mcp_http:bool,pub auth_methods:Vec<String>,pub sign_in_methods:Vec<(String,String)>}
pub fn probe_from(init:&Value)->AcpProbe{
    let capabilities=init.get("agentCapabilities").unwrap_or(&Value::Null);
    let sessions=capabilities.get("sessionCapabilities").unwrap_or(&Value::Null);
    let methods=init.get("authMethods").and_then(Value::as_array).into_iter().flatten().filter_map(|entry|entry.get("id").and_then(Value::as_str)).map(str::to_string).collect::<Vec<_>>();
    AcpProbe{agent_name:init.get("agentInfo").and_then(|info|info.get("title").or_else(||info.get("name"))).and_then(Value::as_str).map(str::to_string),version:init.get("agentInfo").and_then(|info|info.get("version")).and_then(Value::as_str).map(str::to_string),protocol_version:init.get("protocolVersion").and_then(Value::as_f64),load_session:capabilities.get("loadSession").and_then(Value::as_bool)==Some(true),resume_session:cap_of(Some(sessions),"resume"),list_sessions:cap_of(Some(sessions),"list"),image:capabilities.get("promptCapabilities").and_then(|v|v.get("image")).and_then(Value::as_bool)==Some(true),mcp_http:capabilities.get("mcpCapabilities").and_then(|v|v.get("http")).and_then(Value::as_bool)==Some(true),auth_methods:methods,sign_in_methods:init.get("authMethods").and_then(Value::as_array).into_iter().flatten().filter_map(|method|{let id=text(method.get("id"));(!id.is_empty()).then(||{let name=text(method.get("name"));(id.to_string(),if name.is_empty(){id.to_string()}else{name.to_string()})})}).collect()}
}

#[derive(Clone,Debug,Default)]
struct Choice{value:String,name:String}
#[derive(Clone,Debug,Default)]
struct ConfigOption{id:String,category:String,current:String,choices:Vec<Choice>}
fn options_from(raw:&Value)->HashMap<String,ConfigOption>{
    let mut map=HashMap::new();
    for entry in raw.as_array().into_iter().flatten(){
        let id=text(entry.get("id"));if id.is_empty(){continue}
        let choices=entry.get("options").and_then(Value::as_array).into_iter().flatten().flat_map(|option|{
            if option.get("options").and_then(Value::as_array).is_some(){option.get("options").and_then(Value::as_array).cloned().unwrap_or_default()}else if option.get("group").and_then(Value::as_str).is_some(){vec![]}else{vec![option.clone()]}
        }).filter_map(|option|{
            let value=text(option.get("value")).to_string();if value.is_empty(){None}else{Some(Choice{name:{let name=text(option.get("name"));if name.is_empty(){value.clone()}else{name.to_string()}},value})}
        }).collect();
        map.insert(id.to_string(),ConfigOption{id:id.to_string(),category:text(entry.get("category")).to_string(),current:text(entry.get("currentValue")).to_string(),choices});
    }
    map
}
fn model_option(options:&HashMap<String,ConfigOption>)->Option<&ConfigOption>{options.values().find(|o|o.category=="model").or_else(||options.get("model"))}
fn effort_option(options:&HashMap<String,ConfigOption>)->Option<&ConfigOption>{options.values().find(|o|matches!(o.category.as_str(),"thought_level"|"reasoning")).or_else(||options.get("reasoning_effort")).or_else(||options.get("thought_level"))}
fn modes_from(raw:&Value)->Option<Value>{
    let available=raw.get("availableModes").and_then(Value::as_array).into_iter().flatten().filter_map(|mode|{
        let id=text(mode.get("id"));
        if id.is_empty(){return None}
        let name=text(mode.get("name"));
        let label=if name.is_empty(){id.to_string()}else{name.to_string()};
        Some(json!({"id":id,"label":label,"description":one(text(mode.get("description")),200)}))
    }).take(16).collect::<Vec<_>>();
    if available.is_empty(){None}else{Some(json!({"current":raw.get("currentModeId"),"available":available}))}
}
fn models_from(options:&HashMap<String,ConfigOption>,id:&str)->Vec<Value>{model_option(options).map(|option|option.choices.iter().map(|choice|json!({"key":choice.value,"provider":id,"id":choice.value,"name":choice.name})).collect()).unwrap_or_default()}
fn config_of(options:&HashMap<String,ConfigOption>,modes:&Option<Value>,adapter:&str)->Value{
    let models=models_from(options,adapter);let model=model_option(options).map(|m|m.current.clone()).unwrap_or_default();let mut config=json!({"model":if model.is_empty(){Value::Null}else{json!(model)},"thinkingLevel":effort_option(options).map(|o|o.current.clone()),"models":models,"thinkingLevels":effort_option(options).map(|o|o.choices.iter().map(|c|c.value.clone()).collect::<Vec<_>>()).unwrap_or_default()});
    if let Some(modes)=modes{config["permissionMode"]=modes["current"].clone();config["permissionModes"]=modes["available"].clone();}
    config
}

#[derive(Clone)]
struct Permission{wire:Value,choices:HashMap<String,String>,answered:bool}
struct Shared{
    client:Arc<Client>,native_id:Mutex<String>,ready:Notify,accepting:AtomicBool,
    events:UnboundedSender<HarnessEvent>,replay:Mutex<Vec<AcpFold>>,can_replay:AtomicBool,resumed:bool,display:String,
    config:Mutex<Value>,options:Mutex<HashMap<String,ConfigOption>>,modes:Mutex<Option<Value>>,commands:Mutex<Vec<Value>>,todos:Mutex<Vec<TodoItem>>,context:Mutex<Option<(f64,f64)>>,
    tools:Mutex<HashMap<String,(String,Value,String)>>,kinds:Mutex<HashMap<String,String>>,permissions:Mutex<HashMap<String,Permission>>,seen_wire:Mutex<BTreeSet<String>>,unknown:Mutex<BTreeSet<String>>,
    subagents:Mutex<SubagentBook>,open_tools:Mutex<BTreeSet<String>>,turn_open:AtomicBool,assistant_open:AtomicBool,turn_id:Mutex<u64>,cancelled:Mutex<BTreeSet<u64>>,
    /// AcpChat::dispose sets this after it kills the child and answers every open request.
    disposed:AtomicBool,
    probe:Mutex<AcpProbe>,auth_method:Option<String>,tool_env:Vec<(String,String)>,tool_http:AtomicBool,failed:Mutex<Option<String>>,catalog:Arc<Mutex<Vec<Value>>>,
}
impl Shared{
    fn send(&self,event:HarnessEvent){let _=self.events.send(event);}
    /// The reopened session's transcript as the agent replayed it; an agent that cannot replay says so in one line.
    fn replayed(&self)->Vec<Value>{
        let items=acp_updates::items_from_folds(&self.replay.lock().unwrap());
        if items.is_empty()&&self.resumed&&!self.can_replay.load(Ordering::SeqCst){return vec![json!({"kind":"notice","id":"n-seed","level":"info","text":format!("{} continued this session without replaying its transcript.",self.display),"at":now()})]}
        items
    }
    fn replayed_title(&self)->Option<String>{self.replay.lock().unwrap().iter().rev().find_map(|fold|match fold{AcpFold::Title{title}=>Some(title.clone()),_=>None})}
    fn config(&self)->Value{self.config.lock().map(|value|value.clone()).unwrap_or(Value::Null)}
    fn emit_config(&self){
        let config=self.config();
        if let Some(models)=config.get("models").and_then(Value::as_array).filter(|models|!models.is_empty())&&let Ok(mut catalog)=self.catalog.lock(){*catalog=models.clone();}
        self.send(HarnessEvent::Config{config})
    }
    fn apply_options(&self,raw:&Value){let map=options_from(raw);if model_option(&map).is_some(){self.emit_config_with(&map);}}
    fn emit_config_with(&self,map:&HashMap<String,ConfigOption>){let modes=self.modes.lock().ok().and_then(|m|m.clone());let config=config_of(map,&modes,&self.display);let mut out=self.config();for key in ["model","thinkingLevel","models","thinkingLevels"]{if let Some(v)=config.get(key){out[key]=v.clone()}}if let Ok(mut guard)=self.config.lock(){*guard=out}if let Ok(mut guard)=self.options.lock(){*guard=map.clone();}self.emit_config()}
    fn request_permission(self:&Arc<Self>,id:Value,params:&Value){
        let key=id.to_string();if !self.seen_wire.lock().map(|mut seen|seen.insert(key)).unwrap_or(false){return}
        let mut options=Vec::new();let mut map=HashMap::new();
        for option in params.get("options").and_then(Value::as_array).into_iter().flatten().filter(|v|v.is_object()).take(16){
            let option_id=match option.get("optionId"){Some(Value::String(s))=>s.clone(),Some(Value::Number(n))=>n.to_string(),_=>String::new()};if option_id.is_empty(){continue}
            let kind=match option.get("kind"){Some(Value::String(s))=>s.as_str(),Some(Value::Object(k))=>text(k.get("kind")),_=>""};
            let name=text(option.get("name"));let raw=if !name.is_empty(){name.to_string()}else if !kind.is_empty(){kind.to_string()}else{option_id.clone()};let name=one(&raw,200);
            map.insert(name.clone(),option_id);options.push(name);
        }
        if options.is_empty(){self.client.respond(&id,json!({"outcome":{"outcome":"cancelled"}}));return}
        let call=params.get("toolCall").unwrap_or(&Value::Null);let call_id=text(call.get("toolCallId"));let known=self.tools.lock().ok().and_then(|tools|tools.get(call_id).cloned());
        let title=text(call.get("title"));let fallback=text(call.get("name"));let fallback=known.as_ref().map(|v|v.0.clone()).unwrap_or_else(||if fallback.is_empty(){"Allow this?".to_string()}else{fallback.to_string()});let request_id=format!("perm:{id}");
        let raw=known.map(|v|v.1).or_else(||call.get("rawInput").cloned()).unwrap_or_else(||json!({}));let message=some_non_empty(one(&raw.to_string(),500));
        self.permissions.lock().unwrap().insert(request_id.clone(),Permission{wire:id,choices:map,answered:false});
        self.send(HarnessEvent::Request(InteractionRequest{id:request_id,kind:"select".into(),title:one(if title.is_empty(){&fallback}else{title},200),message,options:Some(options),option_details:None,secret:None,created_at:now()}));
    }
    fn answer_all(self:&Arc<Self>){let ids=self.permissions.lock().map(|held|held.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();for id in ids{self.respond_with(&id,Value::Null);}}
    fn respond_with(self:&Arc<Self>,id:&str,answer:Value){
        let outcome={let mut map=match self.permissions.lock(){Ok(map)=>map,Err(_)=>return};let Some(permission)=map.get_mut(id)else{return};if permission.answered{return}permission.answered=true;let chosen=answer.get("value").and_then(Value::as_str).and_then(|name|permission.choices.get(name)).cloned();match chosen{Some(option)=>json!({"outcome":{"outcome":"selected","optionId":option}}),None=>json!({"outcome":{"outcome":"cancelled"}})}};
        self.client.respond(&self.permissions.lock().unwrap().get(id).unwrap().wire,outcome);
    }
    fn on_update(self:&Arc<Self>,update:&Value){
        let fold=acp_updates::fold_update(update,now());
        if !self.accepting.load(Ordering::SeqCst){let mut replay=self.replay.lock().unwrap();if replay.len()<20_000{replay.push(fold)}return}
        let id=update.get("_awuiTurn").and_then(Value::as_u64);
        if let Some(id)=id{if self.cancelled.lock().map(|held|held.contains(&id)).unwrap_or(false){return}}
        match fold {
            // awui drew the prompt when it sent it: the agent's echo would show it twice.
            AcpFold::User{..}=>{}
            AcpFold::Delta{field,delta}=>{
                if !self.assistant_open.swap(true,Ordering::SeqCst){self.send(HarnessEvent::AssistantStart{model:self.config()["model"].as_str().map(str::to_string)});}
                self.send(HarnessEvent::AssistantDelta{field:if field=="thinking"{DeltaField::Thinking}else{DeltaField::Text},delta});
            }
            start@AcpFold::ToolStart{..}=>{
                // The call closes the reply above it; later words start their own.
                self.assistant_open.store(false,Ordering::SeqCst);
                if let AcpFold::ToolStart{tool_call_id,name,args,tool_kind,..}=&start{
                    self.tools.lock().unwrap().insert(tool_call_id.clone(),(name.clone(),args.clone(),tool_kind.clone().unwrap_or_default()));self.open_tools.lock().unwrap().insert(tool_call_id.clone());
                    if let Some(kind)=tool_kind.clone(){if let Ok(mut static_kind)=self.kinds.lock(){static_kind.insert(tool_call_id.clone(),kind);}}
                }
                self.subagents.lock().unwrap().ingest(&start);self.emit(self.group_by_turn(&start));
            }
            AcpFold::ToolUpdate{tool_call_id,output}=>self.send(HarnessEvent::ToolOutput{tool_call_id,output,details:None}),
            fold@AcpFold::ToolEnd{..}=>{self.subagents.lock().unwrap().ingest(&fold);self.open_tools.lock().unwrap().remove(match &fold{AcpFold::ToolEnd{tool_call_id,..}=>tool_call_id,_=>unreachable!()});self.emit(self.group_by_turn(&fold));}
            fold@AcpFold::Subagent{..}=>{if let Some(linked)=self.subagents.lock().unwrap().ingest(&fold){self.send(HarnessEvent::ToolUpdate{tool_call_id:text(linked.get("toolCallId")).to_string(),output:String::new(),details:linked.get("details").cloned()})}}
            AcpFold::Context{used,size,..}=>{*self.context.lock().unwrap()=Some((used,size));}
            AcpFold::Config{options}=>self.apply_options(&options),
            AcpFold::Mode{current_mode_id}=>{if self.modes.lock().unwrap().as_ref().is_some_and(|m|m["available"].as_array().unwrap().iter().any(|mode|mode["id"]==current_mode_id)){self.modes.lock().unwrap().as_mut().unwrap()["current"]=json!(current_mode_id);if let Ok(mut config)=self.config.lock(){config["permissionMode"]=json!(current_mode_id);}self.emit_config();}}
            AcpFold::Commands{commands}=>{*self.commands.lock().unwrap()=commands;}
            AcpFold::Title{title}=>self.send(HarnessEvent::Title{title}),
            AcpFold::Notice{text,..}=>self.send(HarnessEvent::Notice{level:NoticeLevel::Info,text}),
            AcpFold::Todos{todos,..}=>{*self.todos.lock().unwrap()=todos.clone();self.send(HarnessEvent::TodosChanged);}
            AcpFold::Unknown{kind}=>{if self.unknown.lock().unwrap().len()<5&&self.unknown.lock().unwrap().insert(kind.clone()){self.send(HarnessEvent::Notice{level:NoticeLevel::Info,text:format!("{} sent an update awui does not draw yet: {}",self.display,one(&kind,60))});}}
            AcpFold::Ignore=>{}
        }
    }
    fn group_by_turn(&self,fold:&AcpFold)->HarnessEventGroup{
        match fold {
            AcpFold::ToolStart{tool_call_id,name,args,..}=>HarnessEventGroup::Start(ToolStart{tool_call_id:tool_call_id.clone(),name:name.clone(),args:args.clone()}),
            AcpFold::ToolEnd{tool_call_id,output,is_error,details,..}=>HarnessEventGroup::End(ToolEnd{tool_call_id:tool_call_id.clone(),output:output.clone(),is_error:*is_error,details:details.clone()}),
            _=>HarnessEventGroup::Nothing,
        }
    }
}
fn some_non_empty(s:String)->Option<String>{(!s.is_empty()).then_some(s)}
// The adapter coalesces only text; tools stay their own rows.
enum HarnessEventGroup{Start(ToolStart),End(ToolEnd),Nothing}
struct ToolStart{tool_call_id:String,name:String,args:Value}struct ToolEnd{tool_call_id:String,output:String,is_error:bool,details:Option<Value>}
impl Shared { fn emit(&self,group:HarnessEventGroup){match group{HarnessEventGroup::Start(t)=>self.send(HarnessEvent::ToolStart{tool_call_id:t.tool_call_id,name:t.name,args:t.args}),HarnessEventGroup::End(t)=>self.send(HarnessEvent::ToolEnd{tool_call_id:t.tool_call_id,output:t.output,is_error:t.is_error,details:t.details}),HarnessEventGroup::Nothing=>{}}} }

/// One configured ACP agent. Fields stay compatible with the existing registry factory.
#[derive(Clone)]
pub struct AcpAdapter{pub id:String,pub display_name:String,pub program:String,pub args:Vec<String>,pub env:Vec<(String,String)>,pub auth_method:Option<String>,pub state_dir:Option<PathBuf>,pub home:Option<PathBuf>,live:Arc<Mutex<Vec<std::sync::Weak<Shared>>>>,listing:Arc<Mutex<Option<(std::time::Instant,Vec<SessionRow>)>>>,relisting:Arc<AtomicBool>,restored:Arc<AtomicBool>,
    /// The models a live chat's session last listed: ACP has no session-less model call, so the start screen shows these.
    catalog:Arc<Mutex<Vec<Value>>>}
impl Default for AcpAdapter{fn default()->Self{Self::with_config("acp","ACP","")}}
/// Discovery and listing run on the sidebar's request path; an agent that never answers `initialize` must cost seconds, not the
/// transport's two-minute model-turn bound (a `dsh` that is not in ACP mode stalled every `/api/sessions` for 120 s).
const LISTING_BOUND:std::time::Duration=std::time::Duration::from_secs(8);
/// An ACP `session/prompt` answers only when the whole model turn ends; the transport's
/// two-minute default cut off any longer turn as if the agent had finished.
const TURN_BOUND: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);
/// Rows saved under the adapter's state folder so a restart serves the last listing at once.
const LISTING_FILE:&str="sessions.json";
/// The sidebar lists 200 per harness; a cap keeps a huge or hostile cache small.
const LISTING_ROWS:usize=1000;
/// A cache past this is not ours and is ignored whole, never read into memory on a request.
const LISTING_BYTES:u64=2*1024*1024;
#[derive(serde::Serialize,serde::Deserialize)]
struct SavedListing{version:u32,sessions:Vec<SavedSession>}
#[derive(serde::Serialize,serde::Deserialize)]
#[serde(rename_all="camelCase")]
struct SavedSession{native_id:String,title:String,cwd:Option<String>,updated_at:Option<i64>}
impl AcpAdapter{
    pub fn with_config(id:&str,name:&str,program:&str)->Self{Self{id:id.into(),display_name:name.into(),program:program.into(),args:vec![],env:vec![],auth_method:None,state_dir:None,home:None,live:Arc::new(Mutex::new(vec![])),listing:Arc::new(Mutex::new(None)),relisting:Arc::new(AtomicBool::new(false)),restored:Arc::new(AtomicBool::new(false)),catalog:Default::default()}}
    pub fn from_agent(agent:&awui_core::user_config::AcpAgentDef,home:&Path,state_dir:&Path)->Self{
        let name=agent.name.as_deref().unwrap_or(&agent.id);
        let command=awui_core::platform::expand_home(&agent.command,home).to_string_lossy().into_owned();
        Self::configured(&agent.id,name,&command,agent.args.clone(),agent.env.clone(),agent.auth_method.clone(),home.to_path_buf(),state_dir.join("acp").join(&agent.id))
    }
    pub fn configured(id:&str,name:&str,command:&str,args:Vec<String>,env:Vec<(String,String)>,auth_method:Option<String>,home:PathBuf,state_dir:PathBuf)->Self{Self{id:id.into(),display_name:if name.is_empty(){id.into()}else{name.into()},program:command.into(),args,env,auth_method,home:Some(home),state_dir:Some(state_dir),live:Arc::new(Mutex::new(vec![])),listing:Arc::new(Mutex::new(None)),relisting:Arc::new(AtomicBool::new(false)),restored:Arc::new(AtomicBool::new(false)),catalog:Default::default()}}
    pub fn same_agent(&self,agent:&awui_core::user_config::AcpAgentDef)->bool{
        let command=awui_core::platform::expand_home(&agent.command,self.home.as_deref().unwrap_or_else(||Path::new(""))).to_string_lossy().into_owned();
        command==self.program&&agent.args==self.args&&agent.env==self.env&&agent.auth_method==self.auth_method&&agent.name.as_deref().unwrap_or(&agent.id)==self.display_name
    }
    pub fn child_env(&self)->Vec<(String,String)>{crate::launch::child_env(&self.env).into_iter().filter(|(key,_)|!key.starts_with("AWUI_")).collect()}
    pub async fn discover(&self)->HarnessStatus{let cwd=self.home.clone().unwrap_or_else(||PathBuf::from("."));let mut status=self.status();let Ok((client,_updates))=Client::spawn_with_env(&self.program,&self.args,&cwd,&self.child_env())else{status.available=false;status.reason=Some("The ACP agent did not answer initialize. Check its command and arguments under harnesses.acp in config.yml.".into());return status};match client.call_with_timeout("initialize",json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"awui","version":"dev"}}),LISTING_BOUND).await{Ok(init)=>{let probe=probe_from(&init);status.version=probe.version.clone();status.version_detail=probe.agent_name.zip(probe.version).map(|(name,version)|format!("{name} {version}"));},Err(_)=>{status.available=false;status.reason=Some("The ACP agent did not answer initialize. Check its command and arguments under harnesses.acp in config.yml.".into());}}client.kill();status}
    pub async fn probe_agent(&self,cwd:&Path)->Result<(AcpProbe,bool,bool),String>{let(client,_updates)=Client::spawn_with_env(&self.program,&self.args,cwd,&self.child_env()).map_err(|_|"could not start ACP agent".to_string())?;let probe=match client.call_with_timeout("initialize",json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"awui","version":"dev"}}),LISTING_BOUND).await{Ok(init)=>probe_from(&init),Err(error)=>{client.kill();return Err(error)}};if let Some(method)=self.auth_method.as_ref().filter(|method|probe.auth_methods.contains(method)){if let Err(error)=client.call_with_timeout("authenticate",json!({"methodId":method}),LISTING_BOUND).await{client.kill();return Err(error)}}let mut needs_sign_in=false;let mut handshake_error=None;match client.call_with_timeout("session/new",json!({"cwd":self.home.clone().unwrap_or_else(||cwd.to_path_buf()).to_string_lossy(),"mcpServers":[]}),LISTING_BOUND).await{Ok(_)=>{},Err(error)=>{let lower=error.to_ascii_lowercase();if lower.contains("authentication req")||lower.contains("authenticate req")||lower.contains("sign")&&lower.contains("in")&&lower.contains("req"){needs_sign_in=true}else{handshake_error=Some(error)}}}client.kill();if let Some(error)=handshake_error{return Err(error)}Ok((probe,!needs_sign_in,needs_sign_in))}
    pub async fn stored_sessions(&self,cwd:&Path)->Vec<SessionRow>{self.fetch_stored_sessions(cwd).await.unwrap_or_default()}
    /// None when the agent could not be asked at all; Some(empty) when it answered that it keeps no list.
    async fn fetch_stored_sessions(&self,cwd:&Path)->Option<Vec<SessionRow>>{
        let Ok((client,_updates))=Client::spawn_with_env(&self.program,&self.args,cwd,&self.child_env())else{return None};
        let Ok(init)=client.call_with_timeout("initialize",json!({"protocolVersion":1,"clientCapabilities":{}}),LISTING_BOUND).await else{client.kill();return None};
        if !probe_from(&init).list_sessions{client.kill();return Some(vec![])}
        let mut out=Vec::new();
        let mut cursor=None;
        let mut answered=false;
        for _ in 0..20{
            let params=cursor.as_ref().map(|v|json!({"cursor":v})).unwrap_or_else(||json!({}));
            let Ok(result)=client.call_with_timeout("session/list",params,LISTING_BOUND).await else{break};
            answered=true;
            for entry in result.get("sessions").and_then(Value::as_array).into_iter().flatten(){
                let id=text(entry.get("sessionId"));
                if id.is_empty(){continue}
                out.push(SessionRow{native_id:id.into(),title:one(text(entry.get("title")),200),cwd:entry.get("cwd").and_then(Value::as_str).map(str::to_string),updated_at:entry.get("updatedAt").and_then(Value::as_str).and_then(|timestamp|{
                    let parts=timestamp.split_once('T').map(|(d,_)|d).unwrap_or("");
                    let ymd=parts.split('-').filter_map(|part|part.parse::<i64>().ok()).collect::<Vec<_>>();
                    let clock=timestamp.split('T').nth(1).unwrap_or("00:00:00").trim_end_matches('Z').split(':').filter_map(|part|part.parse::<f64>().ok()).collect::<Vec<_>>();
                    if ymd.len()!=3||clock.len()<2{return None}
                    let (year,month,day)=(ymd[0],ymd[1],ymd[2]);let days_from_civil=|y:i64,m:i64,d:i64|{let y=y-(m<=2)as i64;let era=if y>=0{y}else{y-399}/400;let yoe=y-era*400;let doy=(153*(m+if m>2{-3}else{9})+2)/5+d-1;let doe=yoe*365+yoe/4-yoe/100+doy;era*146097+doe-719468};
                    Some(days_from_civil(year,month,day)*86_400_000+clock[0] as i64*3_600_000+clock[1] as i64*60_000+(clock.get(2).copied().unwrap_or(0.0)*1000.0)as i64)
                })});
            }
            let next=result.get("nextCursor").and_then(Value::as_str);
            if next.is_none()||next==cursor.as_deref(){break}
            cursor=next.map(str::to_string);
        }
        client.kill();
        if !answered{return None}
        Some(out)
    }
    fn listing_file(&self)->Option<PathBuf>{self.state_dir.as_ref().map(|dir|dir.join(LISTING_FILE))}
    /// The last listing this adapter saved, bounded whole: a file that is not ours is ignored, never parsed far.
    fn restore_listing(&self)->Option<Vec<SessionRow>>{
        let file=self.listing_file()?;
        let meta=std::fs::metadata(&file).ok()?;
        if !meta.is_file()||meta.len()>LISTING_BYTES{return None}
        let saved:SavedListing=serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
        if saved.version!=1{return None}
        Some(saved.sessions.into_iter().take(LISTING_ROWS).map(|row|SessionRow{native_id:row.native_id,title:row.title,cwd:row.cwd,updated_at:row.updated_at}).collect())
    }
    async fn persist_listing(&self,rows:&[SessionRow]){
        let Some(file)=self.listing_file()else{return};
        let sessions=rows.iter().take(LISTING_ROWS).map(|row|SavedSession{native_id:row.native_id.clone(),title:row.title.clone(),cwd:row.cwd.clone(),updated_at:row.updated_at}).collect::<Vec<_>>();
        let _=awui_core::state::write_json(&file,&SavedListing{version:1,sessions}).await;
    }
    fn relist_behind(&self,handle:&tokio::runtime::Handle,cwd:&Path){
        if self.relisting.swap(true,Ordering::SeqCst){return}
        let(agent,cwd)=(self.clone(),cwd.to_path_buf());
        handle.spawn(async move{agent.relist(&cwd).await;agent.relisting.store(false,Ordering::SeqCst)});
    }
    async fn relist(&self,cwd:&Path)->Vec<SessionRow>{
        let at=std::time::Instant::now();
        match self.fetch_stored_sessions(cwd).await{
            Some(rows)=>{
                if let Ok(mut cached)=self.listing.lock(){*cached=Some((at,rows.clone()))}
                self.persist_listing(&rows).await;
                rows
            }
            None=>{
                // A failed ask keeps the rows a person can still open, and the fresh stamp backs the next ask off.
                let mut kept=Vec::new();
                if let Ok(mut cached)=self.listing.lock(){
                    match cached.as_mut(){
                        Some((stamp,rows))=>{*stamp=at;kept=rows.clone();}
                        None=>{*cached=Some((at,Vec::new()))}
                    }
                }
                kept
            }
        }
    }
    /// Generic ACP does not expose usage without asking the running agent itself.
    pub fn native_usage(&self,_cwd:&Path,_id:&str)->Vec<Value>{Vec::new()}
}

/// ACP's prompt content has inline image data (`model.Content.Image`), so the stored id alone is not enough for the wire.
pub(crate) fn prompt_blocks(text: &str, images: &[Value]) -> Result<Vec<Value>,String> {
    let mut blocks = crate::types::inline_images(images)?.into_iter().map(|image| json!({"type":"image","mimeType":image.mime_type,"data":image.data})).collect::<Vec<_>>();
    blocks.push(json!({"type":"text","text":text}));
    Ok(blocks)
}

fn blank_shared(client:Arc<Client>,tx:UnboundedSender<HarnessEvent>,display:&str,resume:Option<&str>,auth_method:Option<String>,tool_env:Vec<(String,String)>,catalog:Arc<Mutex<Vec<Value>>>)->Arc<Shared>{
    Arc::new(Shared{client,native_id:Mutex::new(resume.unwrap_or_default().to_string()),ready:Notify::new(),accepting:AtomicBool::new(false),events:tx,replay:Mutex::new(vec![]),can_replay:AtomicBool::new(false),resumed:resume.is_some(),display:display.into(),config:Mutex::new(json!({"model":Value::Null,"models":[],"thinkingLevels":[]})),options:Mutex::new(HashMap::new()),modes:Mutex::new(None),commands:Mutex::new(vec![]),todos:Mutex::new(vec![]),context:Mutex::new(None),tools:Mutex::new(HashMap::new()),kinds:Mutex::new(HashMap::new()),permissions:Mutex::new(HashMap::new()),seen_wire:Mutex::new(BTreeSet::new()),unknown:Mutex::new(BTreeSet::new()),subagents:Mutex::new(SubagentBook::default()),open_tools:Mutex::new(BTreeSet::new()),turn_open:AtomicBool::new(false),assistant_open:AtomicBool::new(false),turn_id:Mutex::new(0),cancelled:Mutex::new(BTreeSet::new()),disposed:AtomicBool::new(false),probe:Mutex::new(AcpProbe::default()),auth_method,tool_env,tool_http:AtomicBool::new(true),failed:Mutex::new(None),catalog})
}

impl Adapter for AcpAdapter{
    fn id(&self)->&str{&self.id}fn display_name(&self)->&str{&self.display_name}
    fn is_acp(&self)->bool{true}
    fn same_acp_agent(&self,agent:&awui_core::user_config::AcpAgentDef)->Option<bool>{Some(self.same_agent(agent))}
    fn acp_idle(&self)->Option<bool>{Some(self.live.lock().map(|live|live.iter().all(|child|child.upgrade().is_none_or(|child|child.disposed.load(Ordering::SeqCst)))).unwrap_or(false))}
    fn capabilities(&self)->Capabilities{Capabilities{supports_steer:false,supports_follow_up:false,supports_thinking_level:true,supports_compact:false,supports_extensions:false,supports_interactive_requests:true,supports_rename:false,supports_model_selection:true,supports_fork:false,supports_branches:false,supports_read_only_open:false,read_only_harness:false,supports_account_selection:false,supports_handoff:false,supports_rewind:false,supports_html_render:true,supports_queue_edit:false,read_only_steering:false,supports_permission_mode:true,supports_thinking_default:false,supports_agent_selection:false,supports_resume_command:false,jobs_survive_restart:false,supports_project_folders:true,web_only:false}}
    fn replays_on_open(&self)->bool{true}
    /// No default is invented: the agent states one only once a session opens.
    fn project_catalog(&self,_cwd:&Path)->Option<Value>{Some(json!({"models":self.catalog.lock().map(|models|models.clone()).unwrap_or_default(),"thinkingLevels":[],"defaultModel":null}))}
    fn recent_sessions(&self,roots:&[PathBuf],limit:usize)->Vec<SessionRow>{
        let Some(cwd)=roots.first()else{return vec![]};
        let Some(handle)=tokio::runtime::Handle::try_current().ok()else{return vec![]};
        let mut restored=false;
        let kept={
            let mut cached=match self.listing.lock(){Ok(cached)=>cached,Err(_)=>return vec![]};
            if cached.is_none()&&!self.restored.swap(true,Ordering::SeqCst){
                if let Some(rows)=self.restore_listing(){
                    *cached=Some((std::time::Instant::now(),rows));
                    restored=true;
                }
            }
            cached.clone()
        };
        let rows=match kept{
            Some((at,rows))=>{
                let age=std::time::Duration::from_secs(if rows.is_empty(){120}else{30});
                // Asking means starting the agent, which held the whole sidebar's listing back by half a second
                // twice a minute. The kept rows go out now, and one ask lands behind them.
                if restored||at.elapsed()>=age{self.relist_behind(&handle,cwd);}
                rows
            }
            // A cold listing must not start the agent inside the request: an empty answer goes out now
            // and one ask lands behind it, then the next list (or the next start) carries the rows.
            None=>{self.relist_behind(&handle,cwd);Vec::new()}
        };
        rows.into_iter().take(limit).collect()
    }
    fn open(&self,resume:Option<&str>,cwd:&Path,options:OpenChat)->(Box<dyn LiveChat>,UnboundedReceiver<HarnessEvent>){
        let mut env=self.child_env();env.extend(options.tool_env.clone().unwrap_or_default());
        match Client::spawn_with_env(&self.program,&self.args,cwd,&env){
            Ok((client,_))=>{
                let(tx,rx)=tokio::sync::mpsc::unbounded_channel();
                let shared=blank_shared(client,tx,&self.display_name,resume,self.auth_method.clone(),options.tool_env.unwrap_or_default(),Arc::clone(&self.catalog));
                // A disposed child no longer owns a writer; discard it from the registry
                // only then, even while a read task briefly retains the shared transport.
                if let Ok(mut live)=self.live.lock(){live.push(Arc::downgrade(&shared))}
                let resume=resume.map(str::to_string);let cwd=cwd.to_path_buf();fold_updates(&shared);watch_exit(&shared);start_handshake(Arc::clone(&shared),resume,cwd,options.permission_mode);
                (Box::new(AcpChat{shared}),rx)
            }
            Err(error)=>{let(tx,rx)=tokio::sync::mpsc::unbounded_channel();let message=format!("{} could not start: {error}",self.display_name);let _=tx.send(HarnessEvent::Notice{level:NoticeLevel::Error,text:message.clone()});(Box::new(crate::types::DeadChat{message,events:tx}),rx)}
        }
    }
}
/// Fold the agent's frames on the transport's own reader, in the order they came. Read from a queue beside it, a
/// quick turn's answer (a `session/prompt` result) could overtake the text sent just before it: the chat settled,
/// and the text then arrived for a turn that was over and was dropped.
fn fold_updates(shared:&Arc<Shared>){
    let held=Arc::downgrade(shared);
    shared.client.fold_frames(move|message|{
        let Some(shared)=held.upgrade()else{return};
        match message{
            In::Notify{method,params}if method=="session/update"=>{let outer=text(params.get("sessionId"));let mine=shared.native_id.lock().map(|id|id.clone()).unwrap_or_default();if !outer.is_empty()&&!mine.is_empty()&&outer!=mine{return}if let Some(update)=params.get("update"){shared.on_update(update);}}
            In::Request{id,method,params}if method=="session/request_permission"=>shared.request_permission(id,&params),
            In::Request{id,method,..}=>shared.client.refuse(&id,&method),
            _=>{}
        }
    });
}
fn start_handshake(shared:Arc<Shared>,resume:Option<String>,cwd:PathBuf,kept_mode:Option<String>){tokio::spawn(async move{
    let init=shared.client.call("initialize",json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":{"name":"awui","version":"dev"}})).await;
    let init=match init{Ok(init)=>init,Err(error)=>{fatal(&shared,error);shared.ready.notify_one();return}};
    let probe=probe_from(&init);shared.tool_http.store(probe.mcp_http,Ordering::SeqCst);*shared.probe.lock().unwrap()=probe.clone();
    if resume.is_some()&&!probe.load_session&&!probe.resume_session{fatal(&shared,format!("{} cannot resume a session: it advertises neither loadSession nor resume",shared.display));shared.ready.notify_one();return}
    shared.can_replay.store(probe.load_session,Ordering::SeqCst);
    if let Some(method)=shared.auth_method.as_ref(){if !probe.auth_methods.contains(method){fatal(&shared,format!("{} does not offer the auth method \"{}\" (offered: {})",shared.display,method,if probe.auth_methods.is_empty(){"none".into()}else{probe.auth_methods.join(", ")}));shared.ready.notify_one();return}else if let Err(error)=shared.client.call("authenticate",json!({"methodId":method})).await{fatal(&shared,error);shared.ready.notify_one();return}}
    let servers=crate::tool_launch::generic_acp_servers(&shared.tool_env,probe.mcp_http);let method=if resume.is_some(){if probe.resume_session&&!probe.load_session{"session/resume"}else{"session/load"}}else{"session/new"};
    let mut params=json!({"cwd":cwd.to_string_lossy(),"mcpServers":servers});if let Some(id)=resume.as_deref(){params["sessionId"]=json!(id)}
    match shared.client.call(method,params).await{Ok(result)=>{let id=resume.filter(|s|!s.is_empty()).or_else(||result.get("sessionId").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();*shared.native_id.lock().unwrap()=id.clone();let options=result.get("configOptions").cloned().unwrap_or_else(||json!([]));*shared.modes.lock().unwrap()=modes_from(result.get("modes").unwrap_or(&Value::Null));let modes=shared.modes.lock().unwrap().clone();{let map=options_from(&options);*shared.config.lock().unwrap()=config_of(&map,&modes,&shared.display);*shared.options.lock().unwrap()=map;}
        // The mode the person last picked in this session, before a prompt can run under the agent's own.
        if let Some(mode)=kept_mode.filter(|mode|modes.as_ref().is_some_and(|modes|modes["current"]!=mode.as_str()&&modes["available"].as_array().is_some_and(|all|all.iter().any(|entry|entry["id"]==mode.as_str()))))
            &&shared.client.call("session/set_mode",json!({"sessionId":id,"modeId":mode})).await.is_ok(){
            if let Some(modes)=shared.modes.lock().unwrap().as_mut(){modes["current"]=json!(mode);}shared.config.lock().unwrap()["permissionMode"]=json!(mode);
        }
        shared.accepting.store(true,Ordering::SeqCst);
        // What the agent replayed is the reopened chat's transcript: nothing else will ever show it.
        if shared.resumed{shared.send(HarnessEvent::History{items:shared.replayed()});}
        if let Some(title)=shared.replayed_title(){shared.send(HarnessEvent::Title{title});}
        shared.send(HarnessEvent::Session{native_id:id});shared.emit_config();if shared.resumed{shared.send(HarnessEvent::Ready);}shared.ready.notify_one();},Err(error)=>{fatal(&shared,format!("ACP agent started no session: {error}"));shared.ready.notify_one();}}
});}
/// The chat's end, told once: a child that dies in its handshake or its turn is noticed there and by the exit watcher.
fn fatal(shared:&Arc<Shared>,message:String){
    let message=shared.client.explained(&message);
    {let mut failed=shared.failed.lock().unwrap();if failed.is_some(){return}*failed=Some(message.clone());}
    shared.send(HarnessEvent::Fatal{message});if shared.turn_open.swap(false,Ordering::SeqCst){shared.send(HarnessEvent::Settled);}
}
/// An agent that ends between turns has no call to fail, so its end is watched for: the chat looked alive until the next send.
fn watch_exit(shared:&Arc<Shared>){
    let held=Arc::downgrade(shared);
    shared.client.on_exit(Arc::new(move||{
        let Some(shared)=held.upgrade()else{return};
        if shared.disposed.load(Ordering::SeqCst){return}
        shared.answer_all();
        fatal(&shared,format!("{} stopped unexpectedly",shared.display));
    }));
}

pub struct AcpChat{shared:Arc<Shared>}
impl AcpChat{async fn call_option(shared:Arc<Shared>,id:&str,value:&str)->Result<(),String>{let session=shared.native_id.lock().unwrap().clone();let result=shared.client.call("session/set_config_option",json!({"sessionId":session,"configId":id,"value":value})).await?;if let Some(options)=result.get("configOptions").filter(|v|v.is_array()){let map=options_from(options);shared.emit_config_with(&map);}else{if let Ok(mut options)=shared.options.lock(){for option in options.values_mut(){if option.id==id{option.current=value.to_string();}}}let modes=shared.modes.lock().unwrap().clone();let map=shared.options.lock().unwrap().clone();*shared.config.lock().unwrap()=config_of(&map,&modes,&shared.display);}shared.emit_config();Ok(())}}
impl LiveChat for AcpChat{
    fn native_id(&self)->String{self.shared.native_id.lock().unwrap().clone()}
    fn history(&self)->Vec<Value>{self.shared.replayed()}
    fn config(&self)->Option<Value>{Some(self.shared.config())}
    fn models(&self)->Option<Value>{self.shared.config().get("models").cloned()}
    fn context(&self)->Option<Value>{self.shared.context.lock().unwrap().map(|(tokens,window)|json!({"tokens":tokens,"window":window,"percent":(tokens/window*100.0).round()}))}
    fn commands(&self)->Vec<Value>{self.shared.commands.lock().unwrap().clone()}
    fn todos(&self)->Vec<TodoItem>{self.shared.todos.lock().unwrap().clone()}
    fn prompt_images(&self,images:&[InlineImage])->Result<(),String>{
        let probe=self.shared.probe.lock().unwrap().clone();
        if images.is_empty()||probe.image {Ok(())}else{Err(format!("{} cannot take images in this build",self.shared.display))}
    }
    fn prompt(&self, text: String, source: Option<&'static str>) { self.prompt_with_images(text, source, Vec::new()) }
    fn prompt_with_images(&self, text: String, _: Option<&'static str>, images: Vec<Value>) {
        let shared = Arc::clone(&self.shared);
        tokio::spawn(async move {
            // Resuming pre-seeds `native_id`; it is not evidence that initialize completed.
            // The handshake notifies once. A second prompt must not wait for a second
            // notification, and a failed handshake must end it with the reason, not a hang.
            while !shared.accepting.load(Ordering::SeqCst) {
                if let Some(error) = shared.failed.lock().unwrap().clone() {
                    shared.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error });
                    shared.send(HarnessEvent::Settled);
                    return;
                }
                shared.ready.notified().await;
            }
            let session = shared.native_id.lock().unwrap().clone();
            if session.is_empty() { shared.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: "ACP has no session".into() }); shared.send(HarnessEvent::Settled); return }
            // The browser route always sends stored refs, not the inline data the probe reads.
            if !images.is_empty() && !shared.probe.lock().unwrap().image {
                let message = format!("{} cannot take images in this build", shared.display);
                shared.send(HarnessEvent::Rejected { message: message.clone() });
                shared.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: message });
                shared.send(HarnessEvent::Settled);
                return;
            }
            let blocks = match prompt_blocks(&text, &images) {
                Ok(blocks) => blocks,
                Err(message) => {
                    shared.send(HarnessEvent::Rejected { message: message.clone() });
                    shared.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: message });
                    shared.send(HarnessEvent::Settled);
                    return;
                }
            };
            { let mut held = shared.turn_id.lock().unwrap(); *held += 1; }
            shared.turn_open.store(true, Ordering::SeqCst);
            shared.assistant_open.store(false, Ordering::SeqCst);
            let result = shared.client.call_with_timeout("session/prompt", json!({"sessionId":session,"prompt":blocks}), TURN_BOUND).await;
            match result {
                Ok(value) => {
                    if value.get("stopReason").and_then(Value::as_str).is_some_and(|s| s != "end_turn" && s != "cancelled") {
                        shared.send(HarnessEvent::Notice { level: NoticeLevel::Warning, text: format!("the agent stopped: {}", value["stopReason"]) });
                    }
                },
                Err(error) => {
                    // The agent is gone: that is the chat's end, and telling it settles the turn.
                    if shared.client.is_closed() && !shared.disposed.load(Ordering::SeqCst) { fatal(&shared, format!("{} stopped unexpectedly", shared.display)); }
                    if shared.turn_open.load(Ordering::SeqCst) { shared.send(HarnessEvent::Notice { level: NoticeLevel::Error, text: error }); }
                }
            }
            if shared.turn_open.swap(false, Ordering::SeqCst) { shared.send(HarnessEvent::Settled); }
        });
    }
    fn stop(&self){let session=self.shared.native_id.lock().unwrap().clone();let _=self.shared.client.write(&json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":session}}));self.shared.answer_all();let id=*self.shared.turn_id.lock().unwrap();self.shared.cancelled.lock().unwrap().insert(id);}
    fn respond(&self,id:&str,answer:Value){self.shared.respond_with(id,answer)}
    fn set_config(&self,patch:&Value)->bool{let shared=Arc::clone(&self.shared);
        // A pick on the start screen arrives while the agent still starts: its options are known only then.
        let end=std::time::Instant::now()+std::time::Duration::from_secs(60);
        while !shared.accepting.load(Ordering::SeqCst)&&shared.failed.lock().unwrap().is_none()&&!shared.disposed.load(Ordering::SeqCst)&&std::time::Instant::now()<end{std::thread::sleep(std::time::Duration::from_millis(20));}
        if !shared.accepting.load(Ordering::SeqCst){return false}
        let patch=patch.clone();let mut valid=true;if let Some(model)=patch.get("model").and_then(Value::as_str){let options=shared.options.lock().unwrap();valid=model_option(&options).is_some_and(|o|o.choices.iter().any(|c|c.value==model&&o.category=="model"));}if let Some(level)=patch.get("thinkingLevel").and_then(Value::as_str){let options=shared.options.lock().unwrap();valid&=effort_option(&options).is_some_and(|o|o.choices.iter().any(|c|c.value==level));}if let Some(mode)=patch.get("permissionMode").and_then(Value::as_str){valid&=shared.modes.lock().unwrap().as_ref().is_some_and(|m|m["available"].as_array().unwrap().iter().any(|m|m["id"]==mode));}if !valid{return false}
        // Applied before returning, as the reference awaits its answers: a create's own snapshot and an
        // immediate read must show the model, level and mode the person picked.
        let result=crate::jsonrpc::block_on(async{if let Some(model)=patch.get("model").and_then(Value::as_str){let id=model_option(&shared.options.lock().unwrap()).map(|o|o.id.clone()).unwrap_or_default();Self::call_option(shared.clone(),&id,model).await?;}if let Some(level)=patch.get("thinkingLevel").and_then(Value::as_str){let id=effort_option(&shared.options.lock().unwrap()).map(|o|o.id.clone()).unwrap_or_default();Self::call_option(shared.clone(),&id,level).await?;}if let Some(mode)=patch.get("permissionMode").and_then(Value::as_str){let session=shared.native_id.lock().unwrap().clone();shared.client.call("session/set_mode",json!({"sessionId":session,"modeId":mode})).await?;shared.modes.lock().unwrap().as_mut().unwrap()["current"]=json!(mode);shared.config.lock().unwrap()["permissionMode"]=json!(mode);shared.emit_config();}Ok::<(),String>(())});
        if let Err(error)=result{shared.send(HarnessEvent::Notice{level:NoticeLevel::Error,text:error});return false}
        true
    }
    fn set_permission_mode(&self,mode:&str)->bool{self.set_config(&json!({"permissionMode":mode}))}
    fn tool_kind(&self,id:&str)->Option<&'static str>{self.shared.kinds.lock().unwrap().get(id).map(|s|match s.as_str(){"read"=>"read","edit"=>"edit","command"=>"command","search"=>"search","web"=>"web",_=>"other"})}
    fn refresh_models(&self)->bool{let model=self.config().and_then(|c|c.get("model").and_then(Value::as_str).map(str::to_string));model.is_some_and(|model|self.set_config(&json!({"model":model}))) }
    fn dispose(&self){if self.shared.disposed.swap(true,Ordering::SeqCst){return}self.shared.answer_all();self.shared.client.kill();}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]fn initialize_reads_auth_and_resume_shapes(){let probe=probe_from(&json!({"agentInfo":{"title":"Fake ACP","version":"0.9.1"},"agentCapabilities":{"loadSession":true,"promptCapabilities":{"image":true},"mcpCapabilities":{"http":true},"sessionCapabilities":{"list":{}}},"authMethods":[{"id":"api-key"}]}));assert!(probe.load_session&&probe.list_sessions&&probe.image&&probe.mcp_http);assert_eq!(probe.auth_methods,["api-key"]);}
    #[test]fn modes_are_bounded_in_the_config(){let modes=modes_from(&json!({"currentModeId":"default","availableModes":[{"id":"default","name":"Default","description":"Ask"},{"id":"yolo","name":"Auto"}]})).unwrap();assert_eq!(modes["current"],"default");assert_eq!(modes["available"].as_array().unwrap().len(),2);}
    #[test]fn grouped_flat_options_become_one_model_list(){let map=options_from(&json!([{"id":"model","category":"model","currentValue":"a","options":[{"group":"x","options":[{"value":"a","name":"A"}]},{"options":[{"value":"b"}]}]},{"id":"verbose","type":"boolean","currentValue":true}]));assert_eq!(models_from(&map,"x").iter().map(|m|m["key"].as_str().unwrap()).collect::<Vec<_>>(),["a","b"]);}
    fn scripted(scratch: &crate::testing::Scratch, env: &[(&str, &str)]) -> AcpAdapter {
        let mut vars = vec![("FAKE_ACP_STATE".to_string(), scratch.path.join("state.json").to_string_lossy().into_owned())];
        vars.extend(env.iter().map(|(key, value)| (key.to_string(), value.to_string())));
        AcpAdapter::configured("acp", "Fake ACP", "node", vec![extension_file("../tests/fixtures/fake-acp.mjs").to_string_lossy().into()], vars, None, scratch.path.clone(), scratch.path.join("state"))
    }
    /// Every event until `done`, and a moment more, so a second telling of one end is caught.
    async fn events_until(rx: &mut UnboundedReceiver<HarnessEvent>, done: impl Fn(&HarnessEvent) -> bool) -> Vec<HarnessEvent> {
        let mut out = Vec::new();
        loop {
            let event = tokio::time::timeout(std::time::Duration::from_secs(20), rx.recv()).await.expect("the agent says so in time").expect("the chat is open");
            let last = done(&event);
            out.push(event);
            if last { break }
        }
        while let Ok(Some(event)) = tokio::time::timeout(std::time::Duration::from_millis(300), rx.recv()).await { out.push(event); }
        out
    }
    fn ends(events: &[HarnessEvent]) -> Vec<&str> { events.iter().filter_map(|event| match event { HarnessEvent::Fatal { message } => Some(message.as_str()), _ => None }).collect() }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_agent_that_dies_at_startup_says_why_once() {
        let scratch = crate::testing::Scratch::new("acp-dies-init");
        let (chat, mut rx) = scripted(&scratch, &[("FAKE_ACP_DIE_ON_INIT", "not signed in")]).open(None, &scratch.path, OpenChat::default());
        let events = events_until(&mut rx, |event| matches!(event, HarnessEvent::Fatal { .. })).await;
        let told = ends(&events);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("not signed in"), "{told:?}");
        chat.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_agent_that_dies_in_its_turn_says_why_and_settles_once() {
        let scratch = crate::testing::Scratch::new("acp-dies-turn");
        let (chat, mut rx) = scripted(&scratch, &[]).open(None, &scratch.path, OpenChat::default());
        events_until(&mut rx, |event| matches!(event, HarnessEvent::Config { .. })).await;
        chat.prompt("crash now".into(), None);
        let events = events_until(&mut rx, |event| matches!(event, HarnessEvent::Settled)).await;
        assert_eq!(ends(&events), ["Fake ACP stopped unexpectedly (fake-acp: the provider connection closed)"]);
        assert_eq!(events.iter().filter(|event| matches!(event, HarnessEvent::Settled)).count(), 1, "{events:?}");
        chat.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_agent_that_ends_between_turns_is_noticed() {
        let scratch = crate::testing::Scratch::new("acp-dies-idle");
        let adapter = scripted(&scratch, &[]);
        let (chat, mut rx) = adapter.open(None, &scratch.path, OpenChat::default());
        events_until(&mut rx, |event| matches!(event, HarnessEvent::Config { .. })).await;
        let shared = adapter.live.lock().unwrap()[0].upgrade().unwrap();
        shared.client.kill();
        let events = events_until(&mut rx, |event| matches!(event, HarnessEvent::Fatal { .. })).await;
        assert_eq!(ends(&events), ["Fake ACP stopped unexpectedly"]);
        chat.dispose();
    }

    /// The mode a person picked goes to the agent before the chat takes a prompt; one it does not offer is never sent.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_kept_mode_is_set_before_the_chat_is_ready() {
        for (kept, runs, sent) in [("yolo", "yolo", true), ("no-such-mode", "default", false)] {
            let scratch = crate::testing::Scratch::new("acp-kept-mode");
            let options = OpenChat { permission_mode: Some(kept.to_string()), ..OpenChat::default() };
            let (chat, mut rx) = scripted(&scratch, &[]).open(None, &scratch.path, options);
            let events = events_until(&mut rx, |event| matches!(event, HarnessEvent::Config { .. })).await;
            assert!(ends(&events).is_empty(), "{events:?}");
            assert_eq!(chat.config().unwrap()["permissionMode"], runs);
            let state: Value = std::fs::read_to_string(scratch.path.join("state.json")).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or(Value::Null);
            assert_eq!(state["modeValues"].as_array().is_some_and(|modes| modes.iter().any(|mode| mode["modeId"] == kept)), sent, "{state}");
            chat.dispose();
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_start_screen_lists_the_models_the_last_chat_did() {
        let scratch = crate::testing::Scratch::new("acp-catalog");
        let adapter = scripted(&scratch, &[]);
        assert_eq!(adapter.project_catalog(&scratch.path).unwrap()["models"], json!([]));
        let (chat, mut rx) = adapter.open(None, &scratch.path, OpenChat::default());
        events_until(&mut rx, |event| matches!(event, HarnessEvent::Config { .. })).await;
        let listed = adapter.project_catalog(&scratch.path).unwrap()["models"].clone();
        assert!(!listed.as_array().unwrap().is_empty());
        assert_eq!(Some(listed), chat.models());
        chat.dispose();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_old_listing_goes_out_at_once_and_is_reread_behind() {
        let fixture = extension_file("../tests/fixtures/fake-acp.mjs");
        let scratch = crate::testing::Scratch::new("acp-relist");
        let adapter = AcpAdapter::configured("acp", "Fake ACP", "node", vec![fixture.to_string_lossy().into()], vec![("FAKE_ACP_STATE".into(), scratch.path.join("state.json").to_string_lossy().into())], None, scratch.path.clone(), scratch.path.join("state"));
        let long_ago = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(300)).unwrap();
        let old = SessionRow { native_id: "old".into(), title: "Old".into(), cwd: None, updated_at: None };
        *adapter.listing.lock().unwrap() = Some((long_ago, vec![old]));
        let rows = adapter.recent_sessions(std::slice::from_ref(&scratch.path), 10);
        assert_eq!(rows.iter().map(|row| row.native_id.as_str()).collect::<Vec<_>>(), ["old"]);
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while adapter.listing.lock().unwrap().as_ref().unwrap().0 == long_ago {
            assert!(std::time::Instant::now() < end, "nothing reread the listing");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(adapter.recent_sessions(std::slice::from_ref(&scratch.path), 10).iter().all(|row| row.native_id != "old"));
    }

    /// The cold listing answers without waiting for the agent; the rows land behind it for the next request.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cold_listing_answers_at_once_and_lands_behind() {
        let fixture = extension_file("../tests/fixtures/fake-acp.mjs");
        let scratch = crate::testing::Scratch::new("acp-cold-list");
        let state = scratch.path.join("state.json");
        // The agent sleeps a beat before initialize, so a call that waited for it would already have its rows.
        let slow = format!("sleep 1; exec node '{}'", fixture.to_string_lossy());
        let adapter = AcpAdapter::configured("acp", "Fake ACP", "sh", vec!["-c".into(), slow], vec![("FAKE_ACP_STATE".into(), state.to_string_lossy().into())], None, scratch.path.clone(), scratch.path.join("state"));
        let rows = adapter.recent_sessions(std::slice::from_ref(&scratch.path), 10);
        assert!(rows.is_empty(), "a cold listing must not wait for the agent: {rows:?}");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while adapter.listing.lock().unwrap().as_ref().is_none_or(|(_, rows)| rows.is_empty()) || adapter.relisting.load(Ordering::SeqCst) {
            assert!(std::time::Instant::now() < end, "the background listing never landed");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        let rows = adapter.recent_sessions(std::slice::from_ref(&scratch.path), 10);
        assert!(rows.iter().any(|row| row.native_id == "sess-one"), "{rows:?}");
    }

    /// A restart serves the last listing at once and asks the agent again behind it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_saved_listing_is_served_at_once_on_the_next_start() {
        let fixture = extension_file("../tests/fixtures/fake-acp.mjs");
        let scratch = crate::testing::Scratch::new("acp-saved-list");
        let state = scratch.path.join("state.json");
        let state_dir = scratch.path.join("state");
        let vars = || vec![("FAKE_ACP_STATE".to_string(), state.to_string_lossy().into_owned())];
        let first = AcpAdapter::configured("acp", "Fake ACP", "node", vec![fixture.to_string_lossy().into()], vars(), None, scratch.path.clone(), state_dir.clone());
        let listed = first.relist(&scratch.path).await;
        assert!(listed.iter().any(|row| row.native_id == "sess-one"), "{listed:?}");
        assert!(state_dir.join("sessions.json").is_file(), "the listing was not saved");
        let restarted = AcpAdapter::configured("acp", "Fake ACP", "node", vec![fixture.to_string_lossy().into()], vars(), None, scratch.path.clone(), state_dir);
        let rows = restarted.recent_sessions(std::slice::from_ref(&scratch.path), 10);
        let ids: Vec<&str> = rows.iter().map(|row| row.native_id.as_str()).collect();
        assert_eq!(ids, ["sess-one", "sess-two", "sess-other"], "a restart serves the saved rows: {rows:?}");
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while restarted.relisting.load(Ordering::SeqCst) {
            assert!(std::time::Instant::now() < end, "the fresh ask never finished");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// A failed ask keeps the rows a person can still open instead of wiping them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_failed_ask_keeps_the_kept_rows() {
        let scratch = crate::testing::Scratch::new("acp-failed-relist");
        let adapter = AcpAdapter::configured("acp", "Fake ACP", "awui-no-such-acp-agent", vec![], vec![], None, scratch.path.clone(), scratch.path.join("state"));
        let old = SessionRow { native_id: "old".into(), title: "Old".into(), cwd: None, updated_at: None };
        let long_ago = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(300)).unwrap();
        *adapter.listing.lock().unwrap() = Some((long_ago, vec![old.clone()]));
        let rows = adapter.relist(&scratch.path).await;
        assert_eq!(rows, vec![old.clone()]);
        assert_eq!(adapter.listing.lock().unwrap().clone().unwrap().1, vec![old]);
    }
    #[tokio::test]async fn the_scripted_agent_completes_a_full_session_and_resume(){let fixture=extension_file("../tests/fixtures/fake-acp.mjs");assert!(fixture.exists());let scratch=crate::testing::Scratch::new("acp-full");let state=scratch.path.join("state.json");let adapter=AcpAdapter::configured("acp","Fake ACP","node",vec![fixture.to_string_lossy().to_string()],vec![("FAKE_ACP_STATE".into(),state.to_string_lossy().to_string())],None,scratch.path.clone(),scratch.path.join("state"));let(chats,workspace)=(crate::chats::Chats::new(),awui_core::workspaces::WorkspaceInfo{id:"w".into(),path:scratch.path.to_string_lossy().to_string(),name:"scratch".into(),direnv:None});let chat=chats.create(&adapter,workspace.clone());chat.send("tool diff");let end=std::time::Instant::now()+std::time::Duration::from_secs(10);while chat.status()!=crate::chats::Status::Idle&&std::time::Instant::now()<end{tokio::time::sleep(std::time::Duration::from_millis(20)).await;}assert_eq!(chat.status(),crate::chats::Status::Idle);let tools=chat.items().into_iter().filter(|i|i["kind"]=="tool").collect::<Vec<_>>();assert_eq!(tools.len(),2);assert_eq!(tools[0]["category"],"read");assert_eq!(tools[1]["category"],"edit");assert_eq!(tools[1]["diffStat"]["added"],1);let native=chat.session_id().unwrap().split_once(':').unwrap().1.to_string();let(live,mut events)=adapter.open(Some(&native),&scratch.path,crate::types::OpenChat::default());assert_eq!(live.native_id(),native);let end=std::time::Instant::now()+std::time::Duration::from_secs(5);while std::time::Instant::now()<end{match events.try_recv(){Ok(HarnessEvent::Session{native_id})=>{assert_eq!(native_id,native);break},Ok(_)=>{},Err(tokio::sync::mpsc::error::TryRecvError::Empty)=>tokio::time::sleep(std::time::Duration::from_millis(20)).await,Err(_)=>panic!("closed")}}let history=live.history();assert!(history.iter().any(|i|i["text"]=="first answer"));}
    /// What the server shows, not what the adapter could: nothing used to read the replay it kept.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reopened_chat_shows_the_conversation_the_agent_replays() {
        let fixture = extension_file("../tests/fixtures/fake-acp.mjs");
        let scratch = crate::testing::Scratch::new("acp-reopen");
        let adapter = AcpAdapter::configured("acp", "Fake ACP", "node", vec![fixture.to_string_lossy().into()], vec![("FAKE_ACP_STATE".into(), scratch.path.join("state.json").to_string_lossy().into())], None, scratch.path.clone(), scratch.path.join("state"));
        let workspace = awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: scratch.path.to_string_lossy().into(), name: "scratch".into(), direnv: None };
        let chat = crate::chats::Chats::new().create_with_options(&adapter, workspace, Some("sess-old"), Vec::new(), Some(crate::types::OpenChat::default()));
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while chat.status() != crate::chats::Status::Idle {
            assert!(std::time::Instant::now() < end, "never ready: {:?}", chat.items());
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let said: Vec<Value> = chat.items().iter().map(|item| json!([item["kind"], item["text"]])).collect();
        assert_eq!(said, [json!(["user", "first question"]), json!(["assistant", "first answer"])]);
        assert_eq!(chat.title(), "first question");
        chat.dispose("done");
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reference_only_attachment_obeys_the_initial_image_capability() {
        let fixture = extension_file("../tests/fixtures/fake-acp.mjs");
        let scratch = crate::testing::Scratch::new("acp-ref-image");
        let state = scratch.path.join("state.json");
        // This agent advertises no image capability. Browser routes store refs, not inline bytes.
        let adapter = AcpAdapter::configured("acp","Fake ACP","node",vec![fixture.to_string_lossy().to_string()],vec![("FAKE_ACP_STATE".into(),state.to_string_lossy().to_string()),("FAKE_ACP_NO_LOAD".into(),"1".into())],None,scratch.path.clone(),scratch.path.join("state"));
        let (chats,workspace) = (crate::chats::Chats::new(),awui_core::workspaces::WorkspaceInfo{id:"w".into(),path:scratch.path.to_string_lossy().to_string(),name:"scratch".into(),direnv:None});
        let chat = chats.create(&adapter,workspace.clone());
        let end = std::time::Instant::now()+std::time::Duration::from_secs(10);
        while chat.session_id().is_none() && std::time::Instant::now()<end { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        assert!(chat.session_id().is_some());
        let reference = awui_core::image_store::remember_image("image/jpeg", "aRVSVDI=").expect("stored fixture image");
        chat.send_with_images("the ref must be refused",vec![reference]);
        while !chat.items().iter().any(|item|item["text"]=="Fake ACP cannot take images in this build") && std::time::Instant::now()<end { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        assert!(chat.items().iter().any(|item|item["text"]=="Fake ACP cannot take images in this build"), "the build's lack of image capability is respected even for stored refs");
        let received = std::fs::read(&state).ok().and_then(|bytes|serde_json::from_slice::<Value>(&bytes).ok()).and_then(|value|value.get("promptBlocks").and_then(Value::as_array).cloned()).unwrap_or_default();
        assert!(received.is_empty(), "no attachment appears through the missing capability bypass: {received:?}");
        chat.dispose("done");
    }

    #[tokio::test]
    async fn prompt_images_are_inline_acp_blocks_and_missing_images_reject() {
        let fixture = extension_file("../tests/fixtures/fake-acp.mjs");
        let scratch = crate::testing::Scratch::new("acp-image");
        let state = scratch.path.join("state.json");
        let adapter = AcpAdapter::configured("acp","Fake ACP","node",vec![fixture.to_string_lossy().to_string()],vec![("FAKE_ACP_STATE".into(),state.to_string_lossy().to_string())],None,scratch.path.clone(),scratch.path.join("state"));
        let (chats,workspace) = (crate::chats::Chats::new(),awui_core::workspaces::WorkspaceInfo{id:"w".into(),path:scratch.path.to_string_lossy().to_string(),name:"scratch".into(),direnv:None});
        let chat = chats.create(&adapter,workspace.clone());
        let end = std::time::Instant::now()+std::time::Duration::from_secs(10);
        while chat.session_id().is_none() && std::time::Instant::now()<end { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        assert!(chat.session_id().is_some());
        chat.send_with_images("show",vec![json!({"type":"image","data":"aRVSVDI=","mimeType":"image/jpeg","id":"inline"})]);
        let end = std::time::Instant::now()+std::time::Duration::from_secs(10);
        let mut blocks = Vec::new();
        while blocks.is_empty() && std::time::Instant::now()<end {
            blocks = std::fs::read(&state).ok().and_then(|bytes|serde_json::from_slice::<Value>(&bytes).ok()).and_then(|value|value.get("promptBlocks").and_then(Value::as_array).cloned()).unwrap_or_default();
            if blocks.is_empty() { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        }
        assert_eq!(blocks[0][0],json!({"type":"image","mimeType":"image/jpeg","data":"aRVSVDI="}));
        assert_eq!(blocks[0][1],json!({"type":"text","text":"show"}));
        chat.send_with_images("invalid",vec![json!({"type":"image","id":"missing-image","mimeType":"image/png"})]);
        let end = std::time::Instant::now()+std::time::Duration::from_secs(10);
        while !chat.items().iter().any(|item|item["text"]=="an attached image is missing") && std::time::Instant::now()<end { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        let observed = std::fs::read(&state).ok().and_then(|bytes|serde_json::from_slice::<Value>(&bytes).ok()).and_then(|value|value.get("promptBlocks").and_then(Value::as_array).cloned()).unwrap_or_default();
        assert_eq!(observed.len(),1,"a missing stored image must not become a text-only turn");
        chat.dispose("done");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_second_prompt_does_not_wait_for_another_handshake() {
        let fixture = extension_file("../tests/fixtures/fake-acp.mjs");
        let scratch = crate::testing::Scratch::new("acp-second-prompt");
        let state = scratch.path.join("state.json");
        let adapter = AcpAdapter::configured("acp", "Fake ACP", "node", vec![fixture.to_string_lossy().to_string()], vec![("FAKE_ACP_STATE".into(), state.to_string_lossy().to_string())], None, scratch.path.clone(), scratch.path.join("state"));
        let (chats, workspace) = (crate::chats::Chats::new(), awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: scratch.path.to_string_lossy().to_string(), name: "scratch".into(), direnv: None });
        let chat = chats.create(&adapter, workspace);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while chat.session_id().is_none() && std::time::Instant::now() < deadline { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        assert!(chat.session_id().is_some());
        chat.send("first");
        while chat.status() != crate::chats::Status::Idle && std::time::Instant::now() < deadline { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        assert_eq!(chat.status(), crate::chats::Status::Idle, "the first turn settled");
        // The handshake notifies readiness once; the first prompt consumes it. A second prompt
        // must send its turn instead of waiting for a notification that will never come.
        chat.send("tool second");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !chat.items().iter().any(|item| item["kind"] == "tool") && std::time::Instant::now() < deadline { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        assert!(chat.items().iter().any(|item| item["kind"] == "tool"), "a second prompt ran after the handshake: {:?}", chat.items());
        while chat.status() != crate::chats::Status::Idle && std::time::Instant::now() < deadline { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        assert_eq!(chat.status(), crate::chats::Status::Idle);
        chat.dispose("done");
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_thinking_pick_on_create_is_applied_before_it_returns() {
        let fixture = extension_file("../tests/fixtures/fake-acp.mjs");
        let scratch = crate::testing::Scratch::new("acp-early-level");
        let state = scratch.path.join("state.json");
        let adapter = AcpAdapter::configured("acp", "Fake ACP", "node", vec![fixture.to_string_lossy().to_string()], vec![("FAKE_ACP_STATE".into(), state.to_string_lossy().to_string())], None, scratch.path.clone(), scratch.path.join("state"));
        let (chats, workspace) = (crate::chats::Chats::new(), awui_core::workspaces::WorkspaceInfo { id: "w".into(), path: scratch.path.to_string_lossy().to_string(), name: "scratch".into(), direnv: None });
        // The create route makes the chat, then applies the start screen's pick as a config patch.
        let chat = chats.create(&adapter, workspace);
        chat.set_config(&json!({"thinkingLevel":"high"})).expect("a pick made while the agent starts waits for it");
        assert_eq!(chat.snapshot()["config"]["thinkingLevel"], "high");
        let recorded: Value = std::fs::read(&state).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or(Value::Null);
        assert_eq!(recorded["configValues"], json!([{"configId":"reasoning_effort","value":"high"}]));
        chat.dispose("done");
    }
}
