//! Nearby links are an owner-approved side effect of a temporary pairing window.
//! Untrusted discovery gives socket addresses; mTLS identities produce both screens' words.
//! Each request stores the original pairing socket, so no later or unrelated caller can approve it.
//! The module shares `Computers` because the actual pin store and grant validation live there.
use std::{collections::BTreeMap,net::SocketAddr,sync::{Arc,Mutex}};
use axum::{Json,Router,extract::{Path,Request,State},response::{IntoResponse,Response},routing::{get,post}};
use awui_api::{NearbyComputerResponse,NearbyLinkResponse,NearbyRequest as NearbyView};
use awui_link::{discovery::{DiscoveredComputer,Discovery,MdnsAdvertisement,MdnsRegistration},pairing::{NearbyRequest,sas_words},protocol::*,rpc::{CloseReason,RpcConnection},tls::Fingerprint};
use serde_json::Value;

use super::*;

#[derive(Clone)]
pub(crate) struct NearbySocket {
    pub(crate) name:String,
    pub(crate) address:String,
    pub(crate) rpc:Arc<RpcConnection>,
    pub(crate) words:[String;4],
}
/// Feature-local companions to `Computers`; the standard fields stay independent of linking codes.
pub(crate) struct Nearby {
    pub(crate) discovery:std::sync::RwLock<Arc<dyn Discovery>>,
    pub(crate) advertiser:Box<dyn MdnsRegistration>,
    pub(crate) advertisement:Mutex<Option<MdnsAdvertisement>>,
    pub(crate) incoming:Mutex<BTreeMap<u64,(NearbyRequest,[String;4],Arc<RpcConnection>)>>,
    pub(crate) outgoing:Mutex<BTreeMap<[u8;32],NearbySocket>>,
}
impl Nearby {
    pub(crate) fn new(discovery:Arc<dyn Discovery>,advertiser:Box<dyn MdnsRegistration>)->Self{Self{discovery:std::sync::RwLock::new(discovery),advertiser,advertisement:Default::default(),incoming:Default::default(),outgoing:Default::default()}}
    pub(crate) fn clear(&self){
        self.outgoing.lock().expect("nearby outgoing lock poisoned").clear();
        self.incoming.lock().expect("nearby incoming lock poisoned").clear();
        self.advertisement.lock().expect("nearby advertisement lock poisoned").take();
    }
}

pub(crate) fn routes()->Router<AppState>{
    Router::new().route("/api/computers/nearby",get(list)).route("/api/computers/nearby/{fp}/link",post(start))
}

pub(crate) fn service(state:&AppState,req:&Request)->Result<Arc<Computers>,Response>{
    if let Err(error)=super::settings(state,req){return Err(error)}
    state.computers().cloned().ok_or_else(||error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None))
}
/// Linking a nearby computer pins it: owner only, like minting or redeeming a code.
pub(crate) fn owner_service(state:&AppState,req:&Request)->Result<Arc<Computers>,Response>{
    if let Err(error)=super::owner(state,req){return Err(error)}
    state.computers().cloned().ok_or_else(||error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None))
}
async fn list(State(state):State<AppState>,req:Request)->Response{match service(&state,&req){Ok(computers)=>Json(computers.list_nearby().await).into_response(),Err(error)=>error}}
async fn start(State(state):State<AppState>,Path(fp):Path<String>,req:Request)->Response{let computers=match owner_service(&state,&req){Ok(computers)=>computers,Err(error)=>return error};match computers.request_nearby(&fp).await{Ok(result)=>Json(result).into_response(),Err(error)=>error.into_response()}}

impl Computers {
    pub(crate) fn pending_approvals(&self)->Vec<awui_api::PendingApproval>{
        self.asks.cards().into_iter().map(|ask|awui_api::PendingApproval{id:ask.id,computer:Some(ask.computer),capability:Some(match ask.capability {Capability::Discover=>"discover",Capability::SessionsRead=>"sessions.read",Capability::SessionsWrite=>"sessions.write",Capability::TaskRun=>"task.run",Capability::FsRead=>"fs.read",Capability::FsWrite=>"fs.write",Capability::TermOpen=>"term.open"}.into()),method:Some(ask.method),summary:Some(ask.summary),created_at:Some(ask.created_at),expires_at:Some(ask.expires_at),..Default::default()}).collect()
    }
    pub(crate) fn nearby_views(&self)->Vec<NearbyView>{
        self.expire_nearby();
        self.pairing_lock().as_ref().map(|pairing|pairing.nearby_requests().iter().map(|request|NearbyView{id:request.id,name:request.name.clone(),fingerprint:request.fingerprint.clone(),expires_at:request.expires_at,words:self.nearby.incoming.lock().expect("nearby incoming lock poisoned").get(&request.id).map(|entry|entry.1.clone())}).collect()).unwrap_or_default()
    }
    async fn list_nearby(&self)->Vec<NearbyComputerResponse>{
        let mut result=Vec::new();
        { let discovery=self.nearby.discovery.read().expect("nearby discovery lock poisoned").clone();
          let discoveries=discovery.discover().await.unwrap_or_default();
          for hint in discoveries {
            if let Some(found)=self.probe(hint).await && !result.iter().any(|row: &NearbyComputerResponse|row.fingerprint==found.fingerprint){result.push(found)}
          }
        }
        result
    }
    async fn probe(&self,hint:DiscoveredComputer)->Option<NearbyComputerResponse>{
        let address=hint.address.parse::<SocketAddr>().ok()?;
        let (rpc,peer)=self.manager.dial_discovery(address).await.ok()?;
        let response:LinkHelloResponse=rpc.request_typed(LinkMethod::LinkHello,&EmptyRequest{}).await.ok()?;
        if response.fp!=Fingerprint(peer).to_hex() || response.name.trim().is_empty() || response.name.chars().count()>128 || response.name.chars().any(char::is_control){rpc.close(CloseReason::Closed);return None;}
        Some(NearbyComputerResponse {name:response.name,fingerprint:response.fp,address:address.to_string()})
    }
    async fn request_nearby(self:&Arc<Self>,fingerprint:&str)->Result<NearbyLinkResponse,ComputerError>{
        let peer=awui_link::manager::parse_fingerprint(fingerprint).ok_or_else(||not_found())?;
        if peer==self.manager.fingerprint(){return Err(ComputerError::new(StatusCode::CONFLICT,"already_linked","A computer cannot link to itself"))}
        match self.nearby.outgoing.lock().expect("nearby outgoing lock poisoned").entry(peer) {
            std::collections::btree_map::Entry::Vacant(_)=>{},
            std::collections::btree_map::Entry::Occupied(_)=>return Err(ComputerError::new(StatusCode::CONFLICT,"nearby_pending","A nearby linking request is already waiting")),
        }
        let computer=self.list_nearby().await.into_iter().find(|row|row.fingerprint==fingerprint).ok_or_else(||not_found())?;
        let address=computer.address.parse::<SocketAddr>().map_err(|_|not_found())?;
        let (rpc,actual)=self.manager.dial_discovery(address).await.map_err(nearby_transport_error)?;
        if actual!=peer {rpc.close(CloseReason::Closed);return Err(ComputerError::new(StatusCode::FORBIDDEN,"identity_changed","The nearby computer's identity changed"));}
        let response=        rpc.request_typed::<_,LinkRequestResponse>(LinkMethod::LinkRequest,&awui_link::protocol::LinkRequest{name:Some(self.owner_name())}).await.map_err(nearby_rpc_error)?;
        let expected=sas_words(&self.manager.fingerprint(),&peer);
        if response.words!=expected {rpc.close(CloseReason::Closed);return Err(ComputerError::new(StatusCode::FORBIDDEN,"words_mismatch","The comparison words changed"));};
        if self.manager.address().is_none() {self.manager.listen(self.settings.socket).await.map_err(|_|ComputerError::new(StatusCode::BAD_GATEWAY,"nearby_listener","Nearby discovery cannot start its temporary listener"))?;}
        self.manager.pairing_window().open();
        self.nearby.outgoing.lock().expect("nearby outgoing lock poisoned").insert(peer,NearbySocket{rpc:rpc.clone(),words:response.words.clone(),address:computer.address,name:computer.name});
        Ok(NearbyLinkResponse{words:response.words})
    }
    fn expire_nearby(&self){
        let ids={let mut pairing=self.pairing_lock();if let Some(pairing)=pairing.as_mut(){pairing.prune_nearby_requests(now_ms());pairing.nearby_requests().iter().map(|request|request.id).collect::<Vec<_>>()}else{Vec::new()}};
        self.nearby.incoming.lock().expect("nearby incoming lock poisoned").retain(|id,_|ids.contains(id));
    }
    pub(crate) async fn incoming(service:Arc<Computers>,peer:[u8;32],rpc:Arc<RpcConnection>,params:Value)->Result<Value,LinkError>{
        let fingerprint=Fingerprint(peer).to_hex();
        if fingerprint==service.local_fingerprint(){return Err(LinkError::new(ErrorCode::Conflict,"A computer cannot link to itself"))}
        let greeting:awui_link::protocol::LinkRequest=serde_json::from_value(params).map_err(|_|LinkError::new(ErrorCode::InvalidParams,"The nearby request is malformed"))?;
        if greeting.name.as_deref().is_some_and(|name|name.trim().is_empty()||name.chars().count()>128||name.chars().any(char::is_control)){return Err(LinkError::new(ErrorCode::InvalidParams,"Invalid computer name"))}
        let request={let mut pairing=service.pairing_lock();let Some(pairing)=pairing.as_mut()else{return Err(LinkError::new(ErrorCode::NotLinked,"No linking window is open"))};
            let Some(name)=greeting.name.or_else(||service.nearby_peers.lock().expect("nearby peers lock poisoned").get(&peer).cloned()) else {return Err(LinkError::new(ErrorCode::NotLinked,"Discovery did not authenticate this requester"))};
            pairing.nearby_request(fingerprint.clone(),name, fingerprint,now_ms()).map_err(|error|if error==awui_link::pairing::NearbyError::Full{LinkError::new(ErrorCode::Limit,error.to_string())}else{LinkError::new(ErrorCode::Conflict,error.to_string())})?.clone()};
        let words=sas_words(&service.manager.fingerprint(),&peer);
        service.nearby.incoming.lock().expect("nearby incoming lock poisoned").insert(request.id,(request,words.clone(),rpc));
        Ok(serde_json::to_value(LinkRequestResponse{words}).map_err(internal)?)
    }
    pub(crate) async fn decide(self:&Arc<Self>,id:u64,approve_now:bool)->Result<Option<Computer>,ComputerError>{
        let (request,words,rpc,grant)={
            let mut pairing=self.pairing_lock();let Some(pairing)=pairing.as_mut()else{return Err(not_found())};
            pairing.prune_nearby_requests(now_ms());let request=pairing.take_nearby_request(id).ok_or_else(||not_found())?;
            let grant=pairing.grant();
            let Some((_,words,rpc))=self.nearby.incoming.lock().expect("nearby incoming lock poisoned").remove(&id) else {return Err(not_found())};
            (request,words,rpc,grant)
        };
        if awui_link::manager::parse_fingerprint(&request.fingerprint).is_none_or(|fp|sas_words(&fp,&self.manager.fingerprint())!=words || rpc.peer_fingerprint()!=Some(fp)) {
            return Err(ComputerError::new(StatusCode::FORBIDDEN,"words_mismatch","The nearby request does not match this computer's comparison words"));
        }
        if !approve_now {
            let _=rpc.request(LinkMethod::LinkRequestDecision,&LinkApprovalsRequest{id,words,grant:LinkGrant::default(),grants_to_you:LinkGrant::default()}).await;
            self.manager.retire_nearby(&rpc);rpc.close(CloseReason::Closed);
            self.pairing_lock().take();self.update_pairing_window();
            self.record(AuditEvent::new("link.nearby.decline").computer(request.fingerprint).outcome("deny"));
            return Ok(None);
        }
        let record=ComputerRecord{id:request.fingerprint.clone(),name:request.name.clone(),fingerprint:request.fingerprint.clone(),grant:grant.clone(),created_at:now_ms()/1000,last_seen:None,revoked:false,paused:false,addresses:Vec::new(),outbound_grant:Some(run_joiner_grant())};
        self.insert(record.clone())?;
        if let Err(error)=self.manager.approve_nearby(&rpc) {let _=self.unlink(&request.fingerprint).await;return Err(nearby_rpc_error(error.into()));}
        let reply=rpc.request_typed::<_,EmptyResponse>(LinkMethod::LinkRequestReply,&LinkApprovalsRequest{id,words,grant:grant.into(),grants_to_you:run_joiner_grant().into()}).await;
        if let Err(error)=reply {let _=self.unlink(&request.fingerprint).await;return Err(nearby_rpc_error(error));}
        if let Err(error)=self.manager.promote_nearby(&rpc) {let _=self.unlink(&request.fingerprint).await;return Err(nearby_rpc_error(error.into()));}
        self.pairing_lock().take();self.update_pairing_window();self.manager.clear_nearby_permissions();
        self.record(AuditEvent::new("link.nearby.approve").computer(request.fingerprint.clone()).outcome("allow"));
        self.pairing_lock().take();self.nearby.outgoing.lock().expect("nearby outgoing lock poisoned").clear();
        self.view(&record).map(Some)
    }
}

fn nearby_transport_error(_:awui_link::manager::ManagerError)->ComputerError{ComputerError::new(StatusCode::BAD_GATEWAY,"nearby_unreachable","The nearby computer could not be reached")}
fn nearby_rpc_error(error:awui_link::rpc::RpcError)->ComputerError{match error{awui_link::rpc::RpcError::Link(error) if error.code!=ErrorCode::InternalError =>ComputerError::new(StatusCode::CONFLICT,"nearby_refused",error.message),_=>ComputerError::new(StatusCode::BAD_GATEWAY,"nearby_unreachable","The nearby computer could not be reached")}}
