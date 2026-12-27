//! A linked chat's proxy. The target remains its only writer; permitted commands cross a
//! closed RPC and a bounded local ring serves browser reconnects without forced polling.
use std::{collections::{HashMap,VecDeque},sync::{Arc,atomic::{AtomicU64,Ordering}},time::Duration};
#[derive(Clone)]
struct ComputerErrorString(String);
use axum::{Json,body::Body,extract::{Path,Request,State},http::{HeaderValue,StatusCode,header},response::{IntoResponse,Response}};
use serde_json::{Value,json};
use tokio::sync::{Mutex,broadcast};
use sha2::Digest as _;
use awui_link::protocol::*;
use crate::app::{AppState,error_response,require_grant,trusted_of};
use super::{ComputerError,Computers};

pub(crate) struct Proxy {
    computer:String,
    session:String,
    id:String,
    /// The target's live registry id, distinct from this viewer's stable proxy id.
    remote_id:Mutex<String>,
    last_update:Mutex<String>,
    receipts:Mutex<std::collections::BTreeMap<String,(String,tokio::sync::watch::Sender<Option<Result<SessionCommandResponse,ComputerErrorString>>>)>>,
    seq:AtomicU64,
    bytes:Mutex<usize>,
    snapshot:Mutex<Option<Value>>,
    frames:Mutex<VecDeque<(u64,Value)>>,
    tx:broadcast::Sender<(u64,Value)>,
    generation:AtomicU64,
    connection:std::sync::Mutex<Option<Arc<awui_link::rpc::RpcConnection>>>,
}

#[derive(Clone)]
pub struct RemoteChats {
    inner:Arc<Mutex<HashMap<String,Arc<Proxy>>>>,
    overview:broadcast::Sender<Value>,
    overview_replay:Arc<std::sync::RwLock<VecDeque<Value>>>,
    index:Arc<std::sync::RwLock<std::collections::HashSet<String>>>,
    opening:Arc<Mutex<()>>,
    stopping:tokio::sync::watch::Sender<bool>,
}
impl Default for RemoteChats { fn default()->Self { Self::new() } }
impl RemoteChats {
    pub fn new()->Self {
        let (overview,_)=broadcast::channel(512);
        let (stopping,_)=tokio::sync::watch::channel(false);
        Self { inner:Arc::new(Mutex::new(HashMap::new())),overview,overview_replay:Arc::new(std::sync::RwLock::new(VecDeque::new())),index:Arc::new(std::sync::RwLock::new(Default::default())),opening:Arc::new(Mutex::new(())),stopping }
    }
    pub(crate) fn chat_id(proxy:&Arc<Proxy>)->String{proxy.id.clone()}
    pub(crate) async fn remote_session(&self,id:&str)->Option<(String,String)>{self.proxy(id).await.map(|proxy|(proxy.computer.clone(),proxy.session.clone()))}
    pub fn contains(&self,id:&str)->bool { self.index.read().map(|ids|ids.contains(id)).unwrap_or(false) }
    pub async fn snapshot_images(&self,id:&str)->Option<(String,String)>{
        let proxies=self.inner.lock().await.values().cloned().collect::<Vec<_>>();
        for proxy in proxies {
            let snapshot=proxy.snapshot.lock().await.clone();
            if snapshot.as_ref().is_some_and(|snapshot|contains_image(&snapshot,id)) {
                let remember=serde_json::json!(snapshot);
                let _=rewrite_remote_images(remember,&proxy.id);
                return Some((proxy.computer.clone(),proxy.session.clone()));
            }
        }
        None
    }
    pub fn initial_overview(&self)->Vec<Value> { self.overview_replay.read().map(|events|events.iter().cloned().collect()).unwrap_or_default() }
    pub fn cache_overview(&self,event:Value) {
        if let Ok(mut events)=self.overview_replay.write() {
            events.push_back(event);
            if events.len()>500 { events.pop_front(); }
        }
    }
    pub fn subscribe_overview(&self)->broadcast::Receiver<Value> { self.overview.subscribe() }
    pub async fn publish_overview(&self,event:Value) { let _=self.overview.send(event); }
    pub async fn stop(&self) { self.stopping.send_replace(true); }
    async fn command(&self,service:&Computers,chat:&Proxy,command:SessionCommand,retry:Option<&str>,hash:&str)->Result<SessionCommandResponse,ComputerError>{
        let Some(key) = retry else {return service.call(&chat.computer,LinkMethod::SessionCommand,&SessionCommandRequest{remote_chat_id:chat.remote_id.lock().await.clone(),command,idempotency_key:awui_harness::chats::uuid_v4()}).await};
        crate::idempotency::key_ok(key);
        let receipt_key=key.to_string();
        let (receiver,first)=self.receipt(chat,key,hash).await?;
        if !first {
            let mut receiver=receiver;
            let _=receiver.changed().await;
            return receiver.borrow().clone().expect("a finished command receipt").map_err(|message|ComputerError::new(StatusCode::BAD_GATEWAY,"link_call_failed",message.0));
        }
        let key=format!("cmd-{key}");
        if key.len()>128{return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_idempotency_key","The linked command key is too long"));}
        let call=SessionCommandRequest{remote_chat_id:chat.remote_id.lock().await.clone(),command,idempotency_key:key};
        let response=service.call::<_,SessionCommandResponse>(&chat.computer,LinkMethod::SessionCommand,&call).await;
        let result=response.as_ref().map(Clone::clone).map_err(|error|ComputerErrorString(error.message.clone()));
        self.finish_receipt(chat,receipt_key,result).await;
        response
    }
    async fn finish_receipt(&self,chat:&Proxy,key:String,result:Result<SessionCommandResponse,ComputerErrorString>) {
        let mut receipts=chat.receipts.lock().await;
        // A failed command is not a receipt: the same key may be asked again once the computer is back, and it runs a key once.
        if result.is_err() {if let Some((_,sender))=receipts.remove(&key){let _=sender.send(Some(result));}}
        else if let Some((_,sender))=receipts.get(&key){let _=sender.send(Some(result));}
    }
    async fn receipt(&self,chat:&Proxy,key:&str,hash:&str)->Result<(tokio::sync::watch::Receiver<Option<Result<SessionCommandResponse,ComputerErrorString>>>,bool),ComputerError>{
        let mut receipts=chat.receipts.lock().await;
        if let Some((prior,sender))=receipts.get(key) {
            if prior!=hash{return Err(ComputerError::new(StatusCode::UNPROCESSABLE_ENTITY,"idempotency_key_reused","That idempotency key was used for a different linked command"));}
            if let Some(answer)=sender.borrow().clone() {
                return match answer {
                    Ok(answer)=>Ok(answer).map(|answer|(tokio::sync::watch::channel(Some(Ok(answer))).1,false)),
                    Err(error)=>Err(ComputerError::new(StatusCode::BAD_GATEWAY,"link_call_failed",error.0)),
                }
            }
            return Ok((sender.subscribe(),false))
        }
        if receipts.len()>=1000 {if let Some(oldest)=receipts.keys().next().cloned(){receipts.remove(&oldest);}}
        let (sender,receiver)=tokio::sync::watch::channel(None);
        receipts.insert(key.into(),(hash.into(),sender));
        Ok((receiver,true))
    }
    pub async fn remove_computer(&self,id:&str) {
        let mut map=self.inner.lock().await;
        let removed=map.iter().filter(|(_,chat)|chat.computer==id).map(|(id,_)|id.clone()).collect::<Vec<_>>();
        for id in &removed { map.remove(id); }
        drop(map);
        if let Ok(mut index)=self.index.write() { for id in removed { index.remove(&id); } }
    }
    /// What this computer may do on another changed: the chats open from there are read again, so whether they can
    /// be written to is right without closing them.
    pub(crate) async fn refresh_computer(&self,service:&Computers,id:&str) {
        let chats=self.inner.lock().await.values().filter(|chat|chat.computer==id).cloned().collect::<Vec<_>>();
        for chat in chats {
            let request=SessionHistoryRequest{session_id:chat.session.clone(),tail:false,head_chars:None,tail_chars:None};
            let Ok(history)=service.call::<_,SessionHistoryResponse>(&chat.computer,LinkMethod::SessionHistory,&request).await else{continue};
            let seq=chat.seq.load(Ordering::Acquire).max(history.history.seq);
            self.reset(service,&chat,history.snapshot,seq).await;
        }
    }
    async fn proxy(&self,id:&str)->Option<Arc<Proxy>> { self.inner.lock().await.get(id).cloned() }
    #[doc(hidden)]
    pub async fn proxy_bounds(&self,id:&str)->Option<(usize,usize,usize)> { let proxy=self.proxy(id).await?; let frames=proxy.frames.lock().await; Some((frames.len(),*proxy.bytes.lock().await,proxy.seq.load(Ordering::Acquire) as usize)) }
    #[doc(hidden)]
    pub async fn proxy_frame_facts(&self,id:&str)->Option<Vec<(u64,usize,usize)>> {
        let proxy=self.proxy(id).await?;let frames=proxy.frames.lock().await;
        Some(frames.iter().map(|(seq,event)|{let images=count_computer_images(event);(*seq,serde_json::to_vec(event).map_or(0,|data|data.len()),images)}).collect())
    }
    pub(crate) async fn open(&self,service:&Arc<Computers>,cid:&str,sid:&str)->Result<(Arc<Proxy>,Value),ComputerError> {
        let _opening=self.opening.lock().await;
        if sid.is_empty()||sid.len()>512 { return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_session","The linked session id is invalid")); }
        let record=service.record_remote(cid)?;
        let id=proxy_id(&record.fingerprint,sid);
        let fresh={
            let mut map=self.inner.lock().await;
            if map.contains_key(&id) { false } else {
                let (tx,_)=broadcast::channel(256);
                map.insert(id.clone(),Arc::new(Proxy { computer:record.fingerprint.clone(),session:sid.into(),id:id.clone(),remote_id:Mutex::new(String::new()),receipts:Mutex::new(Default::default()),last_update:Mutex::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0,|time|time.as_millis() as u64).to_string()),seq:AtomicU64::new(0),bytes:Mutex::new(0),snapshot:Mutex::new(None),frames:Mutex::new(VecDeque::new()),tx,generation:AtomicU64::new(0),connection:std::sync::Mutex::new(None) }));
                true
            }
        };
        let chat=self.proxy(&id).await.ok_or_else(||ComputerError::new(StatusCode::INTERNAL_SERVER_ERROR,"proxy_open_failed","Could not open the linked chat"))?;
        // Claim the proxy identity before attaching: every later request must refuse unsupported
        // native paths, including one that arrives before the first snapshot has materialized.
        if let Ok(mut index)=self.index.write() { index.insert(id.clone()); }
        let needs_attach=fresh || chat.snapshot.lock().await.is_none();
        if needs_attach
            && let Err(error)=self.attach(service.clone(),chat.clone(),false).await
        {
            self.inner.lock().await.remove(&id);
            if let Ok(mut index)=self.index.write() { index.remove(&id); }
            return Err(error);
        }
        if let Ok(mut index)=self.index.write() { index.insert(id); }
        let snapshot=self.current(service,&chat).await.ok_or_else(||ComputerError::new(StatusCode::BAD_GATEWAY,"empty_proxy","The linked computer returned no chat snapshot"))?;
        Ok((chat,snapshot))
    }

    fn attach(&self,service:Arc<Computers>,chat:Arc<Proxy>,resume:bool)->std::pin::Pin<Box<dyn Future<Output=Result<(),ComputerError>>+Send+'_>> {
        Box::pin(async move {
        let generation=chat.generation.load(Ordering::Acquire)+1;
        let rpc=service.connection(&chat.computer)?;
        let stream=format!("chat:{}:{}",service.local_fingerprint(),chat.id);
        *chat.connection.lock().expect("proxy connection lock poisoned")=Some(rpc.clone());
        let receiver=rpc.subscribe(&stream);
        let guard=rpc.open_stream(stream.clone()).map_err(|_|ComputerError::new(StatusCode::SERVICE_UNAVAILABLE,"stream_limit","The linked chat stream limit was reached"))?;
        let after=resume.then(||chat.seq.load(Ordering::Acquire));
        let input=SessionAttachRequest{session_id:chat.session.clone(),after_seq:after,stream:Some(stream.clone())};
        let request=rpc.request_typed::<_,SessionAttachResponse>(LinkMethod::SessionAttach,&input);
        let response=match timeout_attach(request).await {
            Ok(response)=>response,
            Err(error)=>{drop(guard);return Err(error); }
        };
        *chat.remote_id.lock().await=response.remote_chat_id.clone();
        let mut reset=response.reset||!resume;
        if resume && response.seq<chat.seq.load(Ordering::Acquire) { reset=true; }
        // Bounds and path redaction belong to LocalComputerHost; never re-serialize the target's
        // full fresh snapshot without applying them.
        if reset {
            let history=service.call::<_,SessionHistoryResponse>(&chat.computer,LinkMethod::SessionHistory,&SessionHistoryRequest{session_id:chat.session.clone(),tail:false,head_chars:None,tail_chars:None}).await;
            match history {
                Ok(history)=>{
                    // The history is read after the attach, so it can hold events the attach's own cursor does not.
                    let cursor=if response.reset { response.seq.max(history.history.seq) } else { chat.seq.load(Ordering::Acquire) };
                    self.reset(&service,&chat,history.snapshot,cursor).await;
                },
                Err(error)=>{drop(guard); return Err(error); }
            }
        }
        drop(response);
        let this=self.clone();
        chat.generation.store(generation,Ordering::Release);
        tokio::spawn(async move { this.forward(service,chat,receiver,guard,generation).await; });
        Ok(())
        })
    }

    /// The source's snapshot as this computer's clients read it: the proxy's id, and what the link allows.
    async fn present(service:&Computers,chat:&Proxy,snapshot:ChatSnapshot,seq:u64)->Value {
        let mut value=serde_json::to_value(snapshot).unwrap_or_else(|_|json!({}));
        value["chatId"]=json!(chat.id);
        value["sessionId"]=json!(format!("@{}/{}",super::short_id(&chat.computer),chat.session));
        value["computer"]=computer_info(service,&chat.computer);
        // The source says what it allows; the owner here may have held this computer back to less.
        if service.held_back(&chat.computer,LinkMethod::SessionCommand).is_err(){value["readOnly"]=json!(true);}
        let read_only=value["readOnly"].as_bool().unwrap_or(false);
        value["capabilities"]["readOnly"]=json!(read_only||!service.manager.is_online(&chat.computer));
        if !service.manager.is_online(&chat.computer){value["readOnly"]=json!(true);}
        value["link"]=json!({"online":service.manager.is_online(&chat.computer),"lastUpdateAt":chat.last_update.lock().await.parse::<u64>().unwrap_or(0),"reconnecting":!service.manager.is_online(&chat.computer)});
        value["lastEventId"]=json!(seq);
        value
    }

    /// The snapshot to hand someone who opens the chat now. Events are kept as frames and never folded into the
    /// stored snapshot, so once some have arrived the stored one is the chat as it was when first opened: the
    /// source is asked again. Offline, or when it does not answer, the stored one and the kept frames must do.
    async fn current(&self,service:&Computers,chat:&Proxy)->Option<Value> {
        let stored=chat.snapshot.lock().await.clone();
        if stored.as_ref().is_some_and(|stored|cursor_of(stored)>=chat.seq.load(Ordering::Acquire))||!service.manager.is_online(&chat.computer) { return stored; }
        let generation=chat.generation.load(Ordering::Acquire);
        let request=SessionHistoryRequest{session_id:chat.session.clone(),tail:false,head_chars:None,tail_chars:None};
        let Ok(history)=service.call::<_,SessionHistoryResponse>(&chat.computer,LinkMethod::SessionHistory,&request).await else { return stored; };
        let value=rewrite_remote_images(Self::present(service,chat,history.snapshot,history.history.seq).await,&chat.id);
        let mut held=chat.snapshot.lock().await;
        // A reconnect or a slower answer may have come between: never put an older transcript back.
        if chat.generation.load(Ordering::Acquire)!=generation||held.as_ref().is_some_and(|held|cursor_of(held)>cursor_of(&value)) { return held.clone(); }
        *held=Some(value.clone());
        Some(value)
    }

    async fn reset(&self,service:&Computers,chat:&Arc<Proxy>,snapshot:ChatSnapshot,seq:u64) {
        let value=Self::present(service,chat,snapshot,seq).await;
        let prior=chat.snapshot.lock().await.clone();
        if prior.as_ref().is_some_and(|prior|prior==&value) { return; }
        let value=rewrite_remote_images(value,&chat.id);
        *chat.snapshot.lock().await=Some(value.clone());
        chat.seq.store(seq,Ordering::Release);
        self.remember(chat,seq,json!({"type":"snapshot","snapshot":value.clone()})).await;
        let _=chat.tx.send((seq,json!({"type":"snapshot","snapshot":value})));
    }

    async fn forward(&self,service:Arc<Computers>,chat:Arc<Proxy>,mut receiver:tokio::sync::mpsc::Receiver<(u64,Value)>,_guard:awui_link::rpc::PushStream,generation:u64) {
        let mut closed=chat.connection.lock().expect("proxy connection lock poisoned").as_ref().map(|rpc|rpc.subscribe_closed()).unwrap_or_else(||tokio::sync::watch::channel(None).1);
        let mut stopping=self.stopping.subscribe();
        while let Ok((seq,event))=receiver.try_recv() {
            self.accept(&service,&chat,seq,event).await;
        }
        let history=service.call::<_,SessionHistoryResponse>(&chat.computer,LinkMethod::SessionHistory,&SessionHistoryRequest{session_id:chat.session.clone(),tail:false,head_chars:None,tail_chars:None}).await;
        if let Ok(history)=history {
            let seq=chat.seq.load(Ordering::Acquire).max(history.history.seq);
            self.reset(&service,&chat,history.snapshot,seq).await;
        }
        loop {
            tokio::select! {
                event=receiver.recv()=>match event {
                    Some((seq,event))=>self.accept(&service,&chat,seq,event).await,
                    None=>break,
                },
                _=closed.changed()=>{let _=chat.tx.send((chat.seq.load(Ordering::Acquire),json!({"type":"computer_status","computer":computer_info(&service,&chat.computer),"message":"Reconnecting to linked computer"})));break;},
                _=stopping.changed()=>{if *stopping.borrow(){return;}},
            }
        }
        reconnect(self,service,chat,generation).await;
    }

    async fn accept(&self,service:&Computers,chat:&Arc<Proxy>,seq:u64,event:Value) {
        if seq<=chat.seq.load(Ordering::Acquire) { return; }
        *chat.last_update.lock().await=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0,|time|time.as_millis() as u64).to_string();
        let event=if event.get("disposed").and_then(Value::as_bool)==Some(true) {
            match service.call::<_,SessionHistoryResponse>(&chat.computer,LinkMethod::SessionHistory,&SessionHistoryRequest{session_id:chat.session.clone(),tail:false,head_chars:None,tail_chars:None}).await {
                Ok(history)=>{let seq=chat.seq.load(Ordering::Acquire).max(history.history.seq);self.reset(service,chat,history.snapshot,seq).await;return;},
                Err(_)=>event,
            }
        } else { event };
        let event=rewrite_remote_images(event,&chat.id);
        self.remember(chat,seq,event.clone()).await;
        chat.seq.store(seq,Ordering::Release);
        let _=chat.tx.send((seq,event));
    }

    async fn remember(&self,chat:&Proxy,seq:u64,event:Value) {
        let size=serde_json::to_vec(&event).map_or(usize::MAX,|data|data.len());
        if size>MAX_PROXY_BYTES { return; }
        let mut frames=chat.frames.lock().await;
        let mut bytes=chat.bytes.lock().await;
        while !frames.is_empty()&&(frames.len()>=MAX_PROXY_FRAMES||*bytes+size>MAX_PROXY_BYTES) {
            if let Some((_,old))=frames.pop_front() { *bytes=bytes.saturating_sub(serde_json::to_vec(&old).map_or(0,|data|data.len())); }
        }
        frames.push_back((seq,event));
        *bytes+=size;
    }
}

/// The last event a snapshot holds.
fn cursor_of(snapshot:&Value)->u64 { snapshot["lastEventId"].as_u64().unwrap_or(0) }

/// Longer than the target's own `SESSION_WAIT`, so its answer arrives rather than this side giving up on it.
const OPEN_TIMEOUT:Duration=Duration::from_secs(60);

async fn timeout_attach<F:Future<Output=Result<R,awui_link::rpc::RpcError>>,R>(call:F)->Result<R,ComputerError> {
    match tokio::time::timeout(Duration::from_secs(20),call).await {
        Ok(Ok(result))=>Ok(result),
        Ok(Err(error))=>Err(ComputerError::new(StatusCode::BAD_GATEWAY,"link_call_failed",error.to_string())),
        Err(_)=>Err(ComputerError::new(StatusCode::GATEWAY_TIMEOUT,"link_call_timeout","The linked computer did not answer in time")),
    }
}
async fn reconnect(remotes:&RemoteChats,service:Arc<Computers>,chat:Arc<Proxy>,generation:u64) {
    let mut stopping=remotes.stopping.subscribe();
    loop {
        if *stopping.borrow()||service.local_record(&chat.computer).is_none()||chat.generation.load(Ordering::Acquire)!=generation { return; }
        if remotes.attach(service.clone(),chat.clone(),true).await.is_ok() { return; }
        tokio::select! {
            _=tokio::time::sleep(Duration::from_millis(250))=>{},
            _=stopping.changed()=>{if *stopping.borrow(){return;}},
        }
    }
}

/// Start a genuine session on the target, never another writer on the viewer.
pub async fn start(State(state):State<AppState>,Path((cid,_workspace)):Path<(String,String)>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.write"){return refusal;}
    let Some(service)=state.computers().cloned()else{return error_response(StatusCode::NOT_FOUND,"computer_not_found","No such linked computer",None)};
    let body=match remote_body(req,1024*1024).await{Ok((body,_))=>body,Err(response)=>return response};
    let request:SessionOpenRequest=match serde_json::from_value(body.clone()){Ok(request)=>request,Err(error)=>return error_response(StatusCode::BAD_REQUEST,"invalid_request",&error.to_string(),None)};
    let record=match service.record_remote(&cid){Ok(record)=>record,Err(error)=>return error.into_response()};
    // Starting a chat runs there: the target's grant to us (outbound) is the level that
    // decides, never the grant this computer gave it here. The target enforces it again.
    if !record.outbound().is_some_and(|grant|grant.allows(Capability::SessionsWrite)) {
        return error_response(StatusCode::FORBIDDEN,"sessions_not_granted","This linked computer does not allow starting chats from here",None);
    }
    match service.call_long::<_,SessionOpenResponse>(&record.fingerprint,LinkMethod::SessionOpen,&request,OPEN_TIMEOUT).await {
        Ok(response)=>{
            let Some(session)=response.session_id.clone()else{return error_response(StatusCode::BAD_GATEWAY,"no_session","The target could not identify its session",None)};
            match service.remotes.open(&service,&public_id_of(&record),&session).await {
                Ok((chat,mut snapshot))=>{
                    snapshot["sessionId"]=json!(format!("@{}/{}",public_id_of(&record),session));
                    snapshot["origin"]=json!("link");
                    (StatusCode::CREATED,Json(json!({"chatId":chat.id,"snapshot":snapshot}))).into_response()
                },
                Err(error)=>error.into_response(),
            }
        },
        Err(error)=>error.into_response(),
    }
}
fn public_id_of(record:&awui_link::store::ComputerRecord)->String{super::public_id(record)}

pub fn proxy_id(computer:&str,session:&str)->String { format!("r-{}-{}",super::short_id(computer),stable_chat_id(computer,session)) }
fn stable_chat_id(computer:&str,session:&str)->String { sha2::Sha256::digest(format!("{computer}\0{session}"))[..8].iter().map(|byte|format!("{byte:02x}")).collect() }
fn computer_info(service:&Computers,id:&str)->Value { service.computer_info(id).map(|info|serde_json::to_value(info).unwrap_or(Value::Null)).unwrap_or_else(||json!({"id":super::short_id(id),"name":"Linked computer","state":"offline"})) }

pub async fn open(State(state):State<AppState>,Path((cid,sid)):Path<(String,String)>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read") { return refusal; }
    let Some(service)=state.computers().cloned() else { return error_response(StatusCode::NOT_FOUND,"computer_not_found","No such linked computer",None); };
    match service.remotes.open(&service,&cid,&sid).await {
        Ok((chat,snapshot))=>Json(json!({"chatId":chat.id,"snapshot":snapshot})).into_response(),
        Err(error)=>error.into_response(),
    }
}

pub async fn events(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response {
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read") { return refusal; }
    let Some(service)=state.computers().cloned() else { return error_response(StatusCode::NOT_FOUND,"chat_not_found","No such chat",None); };
    let Some(chat)=service.remotes.proxy(&id).await else { return error_response(StatusCode::NOT_FOUND,"chat_not_found","No such chat",None); };
    let last=req.headers().get("last-event-id").and_then(|value|value.to_str().ok()).and_then(|value|value.parse::<u64>().ok()).or_else(||crate::app::query_param(&req,"lastEventId").and_then(|value|value.parse().ok()));
    // Listening starts before the kept frames are read, so nothing falls between the two; `through` drops what both hold.
    let mut live=chat.tx.subscribe();
    let (replay,oldest)={
        let frames=chat.frames.lock().await;
        (frames.iter().filter(|(seq,_)|last.is_none_or(|last|*seq>last)).cloned().collect::<Vec<_>>(),frames.front().map(|(seq,_)|*seq))
    };
    let can_replay=last.is_some_and(|last|oldest.is_none_or(|first|last.saturating_add(1)>=first&&last<=chat.seq.load(Ordering::Acquire)));
    let snapshot=if can_replay { None } else { service.remotes.current(&service,&chat).await };
    let mut stopping=service.remotes.stopping.subscribe();
    let (tx,rx)=tokio::sync::mpsc::channel::<Result<bytes::Bytes,std::io::Error>>(64);
    tokio::spawn(async move {
        if tx.send(Ok(bytes::Bytes::from_static(b"retry: 2000\n\n"))).await.is_err() { return; }
        // What the client already has: a snapshot holds every event up to its own cursor, so none of them is sent again.
        let mut through=0;
        if let Some(snapshot)=snapshot {
            through=cursor_of(&snapshot);
            if !send(&tx,through,json!({"type":"snapshot","snapshot":snapshot})).await { return; }
        }
        for (seq,event) in replay {
            if seq<=through { continue; }
            through=seq;
            if !send(&tx,seq,event).await { return; }
        }
        let mut heartbeat=tokio::time::interval(Duration::from_secs(20));
        loop {
            tokio::select! {
                event=live.recv()=>match event {
                    Ok((seq,event))=>{
                        // A snapshot starts the client over (its count too, when the source restarted) and an outage
                        // notice has no number of its own; both always pass.
                        match event["type"].as_str() {
                            Some("snapshot")=>through=seq,
                            Some("computer_status")=>{},
                            _ if seq<=through=>continue,
                            _=>through=seq,
                        }
                        if !send(&tx,seq,event).await{return;}
                    },
                    Err(broadcast::error::RecvError::Lagged(_))=>{if let Some(snapshot)=service.remotes.current(&service,&chat).await{through=cursor_of(&snapshot);let _=send(&tx,through,json!({"type":"snapshot","snapshot":snapshot})).await;}},
                    Err(broadcast::error::RecvError::Closed)=>break,
                },
                _=stopping.changed()=>{if *stopping.borrow(){break;}},
                _=heartbeat.tick()=>{if tx.send(Ok(bytes::Bytes::from_static(b"event: heartbeat\ndata: {}\n\n"))).await.is_err(){break;}},
            }
        }
    });
    let body=Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx));
    let mut response=Response::new(body);
    let headers=response.headers_mut();
    headers.insert(header::CONTENT_TYPE,HeaderValue::from_static("text/event-stream; charset=utf-8"));
    headers.insert(header::CACHE_CONTROL,HeaderValue::from_static("no-cache, no-store, no-transform"));
    headers.insert(header::CONNECTION,HeaderValue::from_static("keep-alive"));
    headers.insert(header::HeaderName::from_static("x-accel-buffering"),HeaderValue::from_static("no"));
    response
}
fn contains_image(value:&Value,id:&str)->bool{match value{Value::Array(items)=>items.iter().any(|item|contains_image(item,id)),Value::Object(fields)=>fields.get("id").and_then(Value::as_str)==Some(id)&&fields.get("mimeType").and_then(Value::as_str).is_some_and(|mime|mime.starts_with("image/"))||fields.values().any(|value|contains_image(value,id)),_=>false}}
pub(crate) fn remember_materialized_images(value:&Value){let _=rewrite_remote_images(value.clone(),"");}

pub(crate) fn rewrite_remote_images(value:Value,proxy:&str)->Value {
    fn walk(value:&mut Value,proxy:&str) {
        match value {
            Value::Array(items)=>for item in items {walk(item,proxy)},
            Value::Object(fields)=>{
                if fields.get("id").and_then(Value::as_str).is_some()
                    && fields.get("mimeType").and_then(Value::as_str).is_some_and(|mime|mime.starts_with("image/"))
                    && !fields.contains_key("computerProxy")
                {
                    if let Some(encoded)=fields.get("data").and_then(Value::as_str)
                        && let Some(image)=awui_core::image_store::remember_image(fields["mimeType"].as_str().unwrap_or(""),encoded)
                    {fields.insert("id".into(),image["id"].clone());}
                    if let Some(data)=fields.get_mut("data"){*data=Value::Null;}
                    let id=fields["id"].as_str().unwrap_or_default().to_string();
                    fields.insert("url".into(),json!(format!("/api/images/{proxy}/{id}")));
                    fields.insert("computerProxy".into(),json!(proxy));
                }
                for value in fields.values_mut() {walk(value,proxy)}
            },
            _=>{},
        }
    }
    let mut value=value;walk(&mut value,proxy);value
}

/// A proxy's normal English routes forward only closed `session.command` operations; local
/// fork/rewind/handoff/checkpoint routes keep their target-path refusal in the gate.
pub async fn get(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response {
    if !state.computers().is_some_and(|computers|computers.remotes.contains(&id)){return crate::app::get_chat(State(state),Path(id),req).await;}
    if let Some(refusal)=require_grant(&state,trusted_of(&req).as_ref(),"chat.read"){return refusal;}
    let Some(service)=state.computers().cloned()else{return error_response(StatusCode::NOT_FOUND,"chat_not_found","No such chat",None)};
    let Some(chat)=service.remotes.proxy(&id).await else{return error_response(StatusCode::NOT_FOUND,"chat_not_found","No such chat",None)};
    let online=service.manager.is_online(&chat.computer);
    let Some(mut snapshot)=service.remotes.current(&service,&chat).await else{return error_response(StatusCode::NOT_FOUND,"chat_not_found","No such chat",None)};
    if !online {
        snapshot["readOnly"]=json!(true);snapshot["capabilities"]["readOnly"]=json!(true);
        // The same snapshot clients receive on their first history/event read must show the outage.
        *chat.snapshot.lock().await=Some(snapshot.clone());
        // Someone already watching may have seen more than the stored snapshot holds; do not take that away from them.
        if cursor_of(&snapshot)>=chat.seq.load(Ordering::Acquire) { let _=chat.tx.send((chat.seq.load(Ordering::Acquire),json!({"type":"snapshot","snapshot":snapshot.clone()}))); }
    }
    snapshot["computer"]=computer_info(&service,&chat.computer);
    snapshot["link"]=json!({"online":online,"lastUpdateAt":chat.last_update.lock().await.parse::<u64>().unwrap_or(0),"reconnecting":!online});
    Json(snapshot).into_response()
}

pub async fn send_message(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response {
    if !state.computers().is_some_and(|computers|computers.remotes.contains(&id)){return crate::app::send_message(State(state),Path(id),req).await;}
    let (service,chat,req)=match remote_write_context(&state,&id,req,"chat.write").await{Ok(context)=>context,Err(response)=>return response};
    let retry=idempotency_key(&req);
    let (body,hash)=match remote_body(req,12*1024*1024).await{Ok(pair)=>pair,Err(response)=>return response};
    let text=body.get("text").and_then(Value::as_str).unwrap_or("");
    if text.trim().is_empty()||text.chars().count()>100_000{return error_response(StatusCode::BAD_REQUEST,"invalid_request","text: must be 1-100000 characters",None)}
    let mode=match parse_mode(body.get("mode").and_then(Value::as_str).unwrap_or("normal")){Ok(mode)=>mode,Err(message)=>return error_response(StatusCode::BAD_REQUEST,"invalid_request",&message,None)};
    let images=match upload_images(&service,&chat,body.get("images").and_then(Value::as_array).cloned().unwrap_or_default()).await{Ok(images)=>images,Err(error)=>return error.into_response()};
    let command=SessionCommand::Send{text:text.into(),images,mode};
    let response=service.remotes.command(&service,&chat,command,retry.as_deref(),&hash).await;
    match response {
        Ok(SessionCommandResponse::Send(accepted))=>(StatusCode::ACCEPTED,Json(json!({"accepted":accepted.accepted,"mode":accepted.mode}))).into_response(),
        Ok(_)=>error_response(StatusCode::BAD_GATEWAY,"unexpected_answer","The target returned the wrong command result",None),
        Err(error)=>error.into_response(),
    }
}

pub async fn abort_chat(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response {
    if !state.computers().is_some_and(|computers|computers.remotes.contains(&id)){return crate::app::abort_chat(State(state),Path(id),req).await;}
    forward_simple(&state,&id,req,"chat.write",|_|Ok(SessionCommand::Stop)).await
}

pub async fn patch_chat_config(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response {
    if !state.computers().is_some_and(|computers|computers.remotes.contains(&id)){return crate::app::patch_chat_config(State(state),Path(id),req).await;}
    forward_simple(&state,&id,req,"chat.write",|body|Ok(SessionCommand::Configure{model:string_field(body,"model"),thinking_level:string_field(body,"thinkingLevel"),permission_mode:string_field(body,"permissionMode"),agent:string_field(body,"agent")})).await
}

pub async fn answer_request(State(state):State<AppState>,Path((id,request_id)):Path<(String,String)>,req:Request)->Response {
    if !state.computers().is_some_and(|computers|computers.remotes.contains(&id)){return crate::app::answer_request(State(state),Path((id,request_id)),req).await;}
    forward_simple(&state,&id,req,"chat.approve",move|body|Ok(SessionCommand::Answer{request_id,answer:serde_json::from_value(body.get("answer").cloned().ok_or_else(||"An answer object is required".to_string())?).map_err(|_|"An answer object is required".to_string())?,denial_reason:string_field(body,"denialReason")})).await
}
pub async fn rename_chat(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response {
    if !state.computers().is_some_and(|computers|computers.remotes.contains(&id)){return crate::app::rename_chat(State(state),Path(id),req).await;}
    forward_simple(&state,&id,req,"chat.write",|body|Ok(SessionCommand::Rename{name:string_field(body,"name").unwrap_or_default()})).await
}
pub async fn change_chat_queue(State(state):State<AppState>,Path(id):Path<String>,req:Request)->Response {
    if !state.computers().is_some_and(|computers|computers.remotes.contains(&id)){return crate::app::change_chat_queue(State(state),Path(id),req).await;}
    forward_simple(&state,&id,req,"chat.write",|body|Ok(SessionCommand::QueueEdit{steering:strings_field(body,"steering")?,follow_up:strings_field(body,"followUp")?})).await
}
async fn remote_body(req:Request,limit:usize)->Result<(Value,String),Response>{
    let parts=axum::body::to_bytes(req.into_body(),limit).await.map_err(|_|error_response(StatusCode::PAYLOAD_TOO_LARGE,"too_large","The linked request exceeds its upload bound",None))?;
    let hash=crate::idempotency::digest(&parts);
    let value=if parts.is_empty(){Value::Null}else{serde_json::from_slice(&parts).map_err(|_|error_response(StatusCode::BAD_REQUEST,"bad_request","Malformed request",None))?};
    if !value.is_null()&&!value.is_object(){return Err(error_response(StatusCode::BAD_REQUEST,"invalid_request","Expected an object body",None))}
    Ok((value,hash))
}
fn idempotency_key(req:&Request)->Option<String>{req.headers().get(crate::idempotency::IDEMPOTENCY_HEADER).and_then(|value|value.to_str().ok()).map(str::to_string).filter(|key|crate::idempotency::key_ok(key))}
fn string_field(body:&Value,key:&str)->Option<String>{body.get(key).and_then(Value::as_str).map(str::to_string)}
fn strings_field(body:&Value,key:&str)->Result<Vec<String>,String>{body.get(key).and_then(Value::as_array).into_iter().flatten().map(|value|value.as_str().map(str::to_string).filter(|text|!text.is_empty()).ok_or_else(||format!("{key} needs nonempty strings"))).collect()}
fn parse_mode(mode:&str)->Result<SendMode,String>{match mode{"normal"=>Ok(SendMode::Normal),"steer"=>Ok(SendMode::Steer),"followUp"=>Ok(SendMode::FollowUp),"stopAndSend"=>Ok(SendMode::StopAndSend),_=>Err("Unknown linked send mode".into())}}
async fn remote_write_context(state:&AppState,id:&str,req:Request,grant:&str)->Result<(std::sync::Arc<Computers>,std::sync::Arc<Proxy>,Request),Response>{
    let Some(service)=state.computers().cloned()else{return Err(error_response(StatusCode::NOT_FOUND,"computer_not_found","No such linked computer",None))};
    let Some(chat)=service.remotes.proxy(id).await else{return Err(error_response(StatusCode::NOT_FOUND,"chat_not_found","No such chat",None))};
    if let Some(trusted)=trusted_of(&req)
        && state.grants(&trusted).is_some_and(|grants|!grants.iter().any(|allowed|allowed==grant))
    {return Err(error_response(StatusCode::FORBIDDEN,"missing_grant", "This session's invitation does not permit this linked command",Some(("grant",json!(grant)))))}
    Ok((service,chat,req))
}

async fn forward_simple(state:&AppState,id:&str,req:Request,grant:&str,make:impl FnOnce(&Value)->Result<SessionCommand,String>)->Response{
    let (service,chat,req)=match remote_write_context(state,id,req,grant).await{Ok(context)=>context,Err(response)=>return response};
    let retry=idempotency_key(&req);
    let (body,hash)=match remote_body(req,1024*1024).await{Ok(pair)=>pair,Err(response)=>return response};
    let command=match make(&body){Ok(command)=>command,Err(message)=>return error_response(StatusCode::BAD_REQUEST,"invalid_request",&message,None)};
    match service.remotes.command(&service,&chat,command,retry.as_deref(),&hash).await {
        Ok(SessionCommandResponse::Stop(accepted)|SessionCommandResponse::QueueEdit(accepted))=>(StatusCode::ACCEPTED,Json(accepted)).into_response(),
        Ok(SessionCommandResponse::Answer(accepted))=>Json(accepted).into_response(),
        Ok(SessionCommandResponse::Rename(accepted))=>Json(accepted).into_response(),
        Ok(SessionCommandResponse::Configure(config))=>Json(config).into_response(),
        Ok(SessionCommandResponse::Steer(Accepted{accepted})|SessionCommandResponse::FollowUp(Accepted{accepted}))=>(StatusCode::ACCEPTED,Json(json!({"accepted":accepted,"mode":"steer"}))).into_response(),
        Ok(_)=>error_response(StatusCode::BAD_GATEWAY,"unexpected_answer","The target returned the wrong command result",None),
        Err(error)=>error.into_response(),
    }
}

async fn upload_images(service:&Computers,chat:&Proxy,images:Vec<Value>)->Result<Vec<String>,ComputerError>{
    use base64::Engine as _;
    if images.len()>MAX_IMAGES_PER_MESSAGE{return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_request","At most four images may be attached to a linked message"))}
    if !service.remotes.proxy(&chat.id).await.is_some_and(|current|current.id==chat.id){return Err(ComputerError::new(StatusCode::NOT_FOUND,"chat_not_found","No such linked chat"))}
    let remote=chat.remote_id.lock().await.clone();
    let mut ids=Vec::new();
    for image in images {
        // A target image id stays at the target. A base64 payload is transported in chunks,
        // then the send names only the target's returned hash, never raw image bytes again.
        if image.get("uploadId").and_then(Value::as_str).is_some(){return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_request","uploadId identifies the upload, not its image bytes; send the image data here"))}
        let data=image.get("data").and_then(Value::as_str).ok_or_else(||ComputerError::new(StatusCode::BAD_REQUEST,"invalid_request","Every linked image needs base64 data"))?;
        let bytes=base64::engine::general_purpose::STANDARD.decode(data).map_err(|_|ComputerError::new(StatusCode::BAD_REQUEST,"invalid_request","Image data is not valid standard base64"))?;
        if bytes.is_empty()||bytes.len()>MAX_IMAGE_BYTES{return Err(ComputerError::new(StatusCode::PAYLOAD_TOO_LARGE,"image_too_large","An image must contain 1-8 MiB"))}
        let mime=image.get("mimeType").and_then(Value::as_str).unwrap_or("");
        let name=image.get("name").and_then(Value::as_str).unwrap_or("attachment");
        let upload_id=awui_harness::chats::uuid_v4();
        for (index,chunk) in bytes.chunks(UPLOAD_CHUNK_BYTES).enumerate() {
            let response:SessionUploadResponse=service.call(&chat.computer,LinkMethod::SessionUpload,&SessionUploadRequest{remote_chat_id:remote.clone(),name:name.into(),mime:mime.into(),bytes:base64::engine::general_purpose::STANDARD.encode(chunk),upload_id:upload_id.clone(),index:index as u32,total_bytes:bytes.len() as u64,last_chunk:(index+1)*UPLOAD_CHUNK_BYTES>=bytes.len()}).await?;
            if response.id.is_empty() && (index+1)*UPLOAD_CHUNK_BYTES>=bytes.len(){return Err(ComputerError::new(StatusCode::BAD_GATEWAY,"image_incomplete","The target did not return the completed image id"));}
            if !response.id.is_empty(){ids.push(response.id);}
        }
    }
    Ok(ids)
}

/// Images are content-addressed by the target's own id, so local fallback also covers its output.
pub async fn image(State(_state):State<AppState>,Path((_proxy,id)):Path<(String,String)>,req:Request)->Response {
    // Keep the ordinary image handler's auth and immutable raster headers; the id is the target's
    // target-issued hash. Viewer-local replay carries ids, never bytes.
    crate::app::image(State(_state),Path(id),req).await
}
async fn send(tx:&tokio::sync::mpsc::Sender<Result<bytes::Bytes,std::io::Error>>,seq:u64,event:Value)->bool { tx.send(Ok(bytes::Bytes::from(format!("id: {seq}\nevent: chat\ndata: {event}\n\n")))).await.is_ok() }
fn count_computer_images(value:&Value)->usize {
    match value {
        Value::Array(values)=>values.iter().map(count_computer_images).sum(),
        Value::Object(fields)=>fields.get("computerProxy").and_then(Value::as_str).map_or(0,|_|1)+fields.values().map(count_computer_images).sum::<usize>(),
        _=>0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_command_that_failed_may_be_asked_again_and_one_that_ran_answers_once() {
        let chats=RemoteChats::new();
        let (tx,_)=broadcast::channel(1);
        let chat=Proxy { computer:"far".into(),session:"s".into(),id:"c".into(),remote_id:Mutex::new("r".into()),receipts:Default::default(),last_update:Default::default(),seq:Default::default(),bytes:Default::default(),snapshot:Default::default(),frames:Default::default(),tx,generation:Default::default(),connection:Default::default() };
        let first=|answer:Result<_,ComputerError>|answer.map(|(_,first):(_,bool)|first).ok();
        assert_eq!(first(chats.receipt(&chat,"k","h").await),Some(true));
        let (mut waiting,_)=chats.receipt(&chat,"k","h").await.ok().unwrap();
        chats.finish_receipt(&chat,"k".into(),Err(ComputerErrorString("offline".into()))).await;
        waiting.changed().await.unwrap();
        assert!(matches!(*waiting.borrow(),Some(Err(_))),"who waited for it hears that it failed");
        assert_eq!(first(chats.receipt(&chat,"k","h").await),Some(true),"asked again");
        chats.finish_receipt(&chat,"k".into(),Ok(SessionCommandResponse::Configure(json!({})))).await;
        assert_eq!(first(chats.receipt(&chat,"k","h").await),Some(false),"it ran, so its answer stands");
    }
}
