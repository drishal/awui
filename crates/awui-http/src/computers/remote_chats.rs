//! Read-only remote chat projection. Its target owns the one live writer and supplies replay
//! through `session.attach`; a bounded local ring serves browser reconnects without forced polling.
use std::{collections::{HashMap,VecDeque},sync::{Arc,atomic::{AtomicU64,Ordering}},time::Duration};
use axum::{Json,body::Body,extract::{Path,Request,State},http::{HeaderValue,StatusCode,header},response::{IntoResponse,Response}};
use serde_json::{Value,json};
use tokio::sync::{Mutex,broadcast};
use sha2::Digest as _;
use awui_link::protocol::*;
use crate::app::{AppState,error_response,require_grant,trusted_of};
use super::{ComputerError,Computers,public_id};

struct Proxy {
    computer:String,
    session:String,
    id:String,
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
    stopping:tokio::sync::watch::Sender<bool>,
}
impl Default for RemoteChats { fn default()->Self { Self::new() } }
impl RemoteChats {
    pub fn new()->Self {
        let (overview,_)=broadcast::channel(512);
        let (stopping,_)=tokio::sync::watch::channel(false);
        Self { inner:Arc::new(Mutex::new(HashMap::new())),overview,overview_replay:Arc::new(std::sync::RwLock::new(VecDeque::new())),index:Arc::new(std::sync::RwLock::new(Default::default())),stopping }
    }
    pub fn contains(&self,id:&str)->bool { self.index.read().map(|ids|ids.contains(id)).unwrap_or(false) }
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
    pub async fn remove_computer(&self,id:&str) {
        let mut map=self.inner.lock().await;
        let removed=map.iter().filter(|(_,chat)|chat.computer==id).map(|(id,_)|id.clone()).collect::<Vec<_>>();
        for id in &removed { map.remove(id); }
        drop(map);
        if let Ok(mut index)=self.index.write() { for id in removed { index.remove(&id); } }
    }
    async fn proxy(&self,id:&str)->Option<Arc<Proxy>> { self.inner.lock().await.get(id).cloned() }
    async fn open(&self,service:&Arc<Computers>,cid:&str,sid:&str)->Result<(Arc<Proxy>,Value),ComputerError> {
        if sid.is_empty()||sid.len()>512 { return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_session","The linked session id is invalid")); }
        let record=service.record_remote(cid)?;
        let id=format!("r-{}-{}",public_id(&record),stable_chat_id(&record.fingerprint,sid));
        let fresh={
            let mut map=self.inner.lock().await;
            if map.contains_key(&id) { false } else {
                let (tx,_)=broadcast::channel(256);
                map.insert(id.clone(),Arc::new(Proxy { computer:record.fingerprint.clone(),session:sid.into(),id:id.clone(),seq:AtomicU64::new(0),bytes:Mutex::new(0),snapshot:Mutex::new(None),frames:Mutex::new(VecDeque::new()),tx,generation:AtomicU64::new(0),connection:std::sync::Mutex::new(None) }));
                true
            }
        };
        let chat=self.proxy(&id).await.ok_or_else(||ComputerError::new(StatusCode::INTERNAL_SERVER_ERROR,"proxy_open_failed","Could not open the linked chat"))?;
        let needs_attach=fresh || {
            let snapshot=chat.snapshot.lock().await;
            snapshot.is_none()
        };
        if needs_attach { self.attach(service.clone(),chat.clone(),false).await?; }
        if let Ok(mut index)=self.index.write() { index.insert(id); }
        let snapshot=chat.snapshot.lock().await.clone().ok_or_else(||ComputerError::new(StatusCode::BAD_GATEWAY,"empty_proxy","The linked computer returned no chat snapshot"))?;
        Ok((chat,snapshot))
    }

    fn attach(&self,service:Arc<Computers>,chat:Arc<Proxy>,resume:bool)->std::pin::Pin<Box<dyn Future<Output=Result<(),ComputerError>>+Send+'_>> {
        Box::pin(async move {
        let generation=chat.generation.fetch_add(1,Ordering::AcqRel)+1;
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
            Err(error)=>{eprintln!("awui: attach refused: code={} message={}",error.code,error.message);drop(guard); return Err(error); }
        };
        let mut reset=response.reset||!resume;
        if resume && response.seq<chat.seq.load(Ordering::Acquire) { reset=true; }
        // Bounds and path redaction belong to LocalComputerHost; never re-serialize the target's
        // full fresh snapshot without applying them.
        if reset {
            let history=service.call::<_,SessionHistoryResponse>(&chat.computer,LinkMethod::SessionHistory,&SessionHistoryRequest{session_id:chat.session.clone(),tail:false,head_chars:None,tail_chars:None}).await;
            match history {
                Ok(history)=>{
                    let cursor=if response.reset { response.seq } else { chat.seq.load(Ordering::Acquire).max(history.history.seq) };
                    self.reset(&service,&chat,history.snapshot,cursor).await;
                },
                Err(error)=>{drop(guard); return Err(error); }
            }
        }
        let cursor=response.seq;
        drop(response);
        let this=self.clone();
        tokio::spawn(async move { this.forward(service,chat,receiver,guard,cursor,generation).await; });
        Ok(())
        })
    }

    async fn reset(&self,service:&Computers,chat:&Arc<Proxy>,snapshot:ChatSnapshot,seq:u64) {
        let mut value=serde_json::to_value(snapshot).unwrap_or_else(|_|json!({}));
        value["chatId"]=json!(chat.id);
        value["sessionId"]=json!(format!("@{}/{}",super::short_id(&chat.computer),chat.session));
        value["computer"]=computer_info(service,&chat.computer);
        value["capabilities"]=json!({"readOnly":true});
        value["readOnly"]=json!(true);
        value["lastEventId"]=json!(seq);
        let prior=chat.snapshot.lock().await.clone();
        if prior.as_ref().is_some_and(|prior|prior==&value) { return; }
        *chat.snapshot.lock().await=Some(value.clone());
        chat.seq.store(seq,Ordering::Release);
        self.remember(chat,seq,json!({"type":"snapshot","snapshot":value.clone()})).await;
        let _=chat.tx.send((seq,json!({"type":"snapshot","snapshot":value})));
    }

    async fn forward(&self,service:Arc<Computers>,chat:Arc<Proxy>,mut receiver:tokio::sync::mpsc::Receiver<(u64,Value)>,_guard:awui_link::rpc::PushStream,connect_seq:u64,generation:u64) {
        let mut closed=chat.connection.lock().expect("proxy connection lock poisoned").as_ref().map(|rpc|rpc.subscribe_closed()).unwrap_or_else(||tokio::sync::watch::channel(None).1);
        let mut stopping=self.stopping.subscribe();
        let cursor=connect_seq;
        loop {
            match receiver.try_recv() {
                Ok((seq,event)) if seq>cursor&&seq>chat.seq.load(Ordering::Acquire)=>self.accept(&service,&chat,seq,event).await,
                Ok(_)=>{},
                Err(_)=>break,
            }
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
        let event=if event.get("disposed").and_then(Value::as_bool)==Some(true) {
            match service.call::<_,SessionHistoryResponse>(&chat.computer,LinkMethod::SessionHistory,&SessionHistoryRequest{session_id:chat.session.clone(),tail:false,head_chars:None,tail_chars:None}).await {
                Ok(history)=>{self.reset(service,chat,history.snapshot,seq).await;return;},
                Err(_)=>event,
            }
        } else { event };
        self.remember(chat,seq,event.clone()).await;
        chat.seq.store(seq,Ordering::Release);
        let _=chat.tx.send((seq,event));
    }

    async fn remember(&self,chat:&Proxy,seq:u64,event:Value) {
        let size=serde_json::to_vec(&event).map_or(0,|data|data.len());
        let mut frames=chat.frames.lock().await;
        let mut bytes=chat.bytes.lock().await;
        while !frames.is_empty()&&(frames.len()>=MAX_PROXY_FRAMES||*bytes+size>MAX_PROXY_BYTES) {
            if let Some((_,old))=frames.pop_front() { *bytes=bytes.saturating_sub(serde_json::to_vec(&old).map_or(0,|data|data.len())); }
        }
        frames.push_back((seq,event));
        *bytes+=size;
    }
}

fn chat_stream(computer:&str,session:&str)->String { format!("chat:{computer}:{session}") }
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
        if *stopping.borrow()||service.local_record(&chat.computer).is_none()||chat.generation.load(Ordering::Acquire)!=generation { eprintln!("awui: reconnect done stop={} missing={} generation={}/{}",*stopping.borrow(),service.local_record(&chat.computer).is_none(),chat.generation.load(Ordering::Acquire),generation);return; }
        eprintln!("awui: reconnect attempt");
        if let Err(error)=remotes.attach(service.clone(),chat.clone(),true).await { eprintln!("awui: reconnect attempt ended: {}",error.message); } else { return; }
        tokio::select! {
            _=tokio::time::sleep(Duration::from_millis(250))=>{},
            _=stopping.changed()=>{if *stopping.borrow(){return;}},
        }
    }
}

fn stable_chat_id(computer:&str,session:&str)->String { sha2::Sha256::digest(format!("{computer}\0{session}"))[..8].iter().map(|byte|format!("{byte:02x}")).collect() }
fn computer_info(service:&Computers,id:&str)->Value { service.computer_info(id).map(|info|serde_json::to_value(info).unwrap_or(Value::Null)).unwrap_or_else(||json!({"id":super::short_id(id),"name":"Linked computer","state":"offline"})) }

#[axum::debug_handler(state=AppState)]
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
    let (replay,oldest)={
        let frames=chat.frames.lock().await;
        (frames.iter().filter(|(seq,_)|last.is_none_or(|last|*seq>last)).cloned().collect::<Vec<_>>(),frames.front().map(|(seq,_)|*seq))
    };
    let can_replay=last.is_some_and(|last|oldest.is_none_or(|first|last.saturating_add(1)>=first&&last<=chat.seq.load(Ordering::Acquire)));
    let snapshot=chat.snapshot.lock().await.clone();
    let mut live=chat.tx.subscribe();
    let mut stopping=service.remotes.stopping.subscribe();
    let (tx,rx)=tokio::sync::mpsc::channel::<Result<bytes::Bytes,std::io::Error>>(64);
    tokio::spawn(async move {
        if tx.send(Ok(bytes::Bytes::from_static(b"retry: 2000\n\n"))).await.is_err() { return; }
        if !can_replay
            && let Some(snapshot)=snapshot
            && !send(&tx,snapshot["lastEventId"].as_u64().unwrap_or(0),json!({"type":"snapshot","snapshot":snapshot})).await
        { return; }
        for (seq,event) in replay { if !send(&tx,seq,event).await { return; } }
        let mut heartbeat=tokio::time::interval(Duration::from_secs(20));
        loop {
            tokio::select! {
                event=live.recv()=>match event {
                    Ok((seq,event))=>{if !send(&tx,seq,event).await{return;}},
                    Err(broadcast::error::RecvError::Lagged(_))=>{if let Some(snapshot)=chat.snapshot.lock().await.clone(){let _=send(&tx,snapshot["lastEventId"].as_u64().unwrap_or(0),json!({"type":"snapshot","snapshot":snapshot})).await;}},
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
async fn send(tx:&tokio::sync::mpsc::Sender<Result<bytes::Bytes,std::io::Error>>,seq:u64,event:Value)->bool { tx.send(Ok(bytes::Bytes::from(format!("id: {seq}\nevent: chat\ndata: {event}\n\n")))).await.is_ok() }
