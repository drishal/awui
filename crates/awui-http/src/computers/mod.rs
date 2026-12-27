//! Owner routes and the two sides of a linked computer.
//! The HTTP owner manages pins here; the TLS host resolves a caller's grant from persisted state per call.
//! A proxy never enters `ChatManager`, so only the session's home computer can own a harness writer.

use std::{collections::HashMap, net::SocketAddr, path::PathBuf, sync::{Arc, Mutex}, time::Duration};
use axum::{Json, Router, extract::{Path as HttpPath, Request, State}, http::StatusCode, response::{IntoResponse, Response}, routing::{delete, get, post}};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use awui_core::user_config::UserConfig;
use awui_link::{discovery::{CommandRunner as _,MdnsService,TailscaleProbe,MdnsProbe},audit::{Audit,AuditEvent}, cert::IdentityCertificate, grants::Grant, identity::Identity, manager::{Computer as PeerComputer,LinkManager,ManagerConfig,ReconnectIntervals}, pairing::{LinkCode,PairingWindow as PairingState}, protocol::*, rpc::{PeerHost,RpcConnection}, store::{ComputerRecord,ComputerStore,NewComputer}, tls::Fingerprint};
use crate::app::{AppState, error_response, object_body, require_grant, require_owner, trusted_of};

pub mod asks;
pub mod continue_on;
pub(crate) mod files;
pub(crate) mod handoffs;
pub mod local_host;
pub(crate) mod local_terms;
pub(crate) mod terminal_service;
pub(crate) mod terms;
pub mod remote_chats;
pub mod remote_host;
pub(crate) mod remote_terms;
pub(crate) mod wire_seed;
pub mod sessions_merge;
mod nearby;

const MAX_REQUEST_BYTES: usize = 16 * 1024;
const MAX_FOLDERS: usize = 64;
const MAX_HARNESSES: usize = 64;

#[derive(Clone)]
pub struct LinkSettings { pub enabled: bool, pub name: String, pub reachable_on: Option<String>, pub socket: SocketAddr }
impl LinkSettings {
    pub async fn resolve(config: Option<&UserConfig>) -> Result<Option<Self>, String> {
        if std::env::var("AWUI_LINK").is_ok_and(|value| value == "0") { return Ok(None); }
        let Some(file)=config.and_then(|config|config.link.as_ref()) else{return Ok(None)};
        if !file.enabled { return Ok(None); }
        let socket=match file.reachable_on.as_deref(){
            Some("tailscale")=>SocketAddr::new(tailscale_ip().await?,file.port),
            Some("network")=>{
                let address=std::net::UdpSocket::bind("0.0.0.0:0").and_then(|probe|{probe.connect("192.0.2.1:9")?;Ok(probe.local_addr()?.ip())}).map_err(|_|"link.reachable_on: network could not select a local IPv4 address".to_string())?;
                if !address.is_ipv4()||address.is_loopback()||address.is_unspecified(){return Err("link.reachable_on: network requires a non-loopback IPv4 interface".into());}
                SocketAddr::new(address,file.port)
            },
            Some(_) => file.socket_address().expect("validated link socket"),
            // Absent link.reachable_on uses the loopback default only for an in-process fixture:
            // public daemons must choose an advertised address before exposing a link listener.
            None if std::env::var_os("AWUI_TESTING").is_some()=>SocketAddr::from(([127,0,0,1],file.port)),
            None=>return Err("link.reachable_on must select tailscale, network, or an explicit numeric host:port".into()),
        };
        Ok(Some(Self{ enabled: true, name: file.name.clone().unwrap_or_else(computer_name), reachable_on: file.reachable_on.clone(), socket }))
    }
}

async fn tailscale_ip() -> Result<std::net::IpAddr,String> {
    let output=awui_link::discovery::TokioCommandRunner.run("tailscale",&["ip","-4"],Duration::from_secs(2),4096).await.map_err(|_|"could not determine this computer's Tailscale IPv4 address".to_string())?;
    if output.status!=Some(0){return Err("tailscale did not provide an IPv4 address".into());}
    let text=String::from_utf8(output.stdout).map_err(|_|"tailscale returned an invalid IPv4 address".to_string())?;
    let ip=text.trim().parse::<std::net::IpAddr>().map_err(|_|"tailscale returned an invalid IPv4 address".to_string())?;
    if ip.is_loopback()||ip.is_unspecified(){return Err("tailscale returned an invalid binding address".into());}
    Ok(ip)
}

pub struct Computers {
    pub settings: LinkSettings,
    owner_name: Mutex<String>,
    pub manager: Arc<LinkManager>,
    store: Mutex<ComputerStore>,
    pairing: Mutex<Option<PairingState>>,
    outbound_pairing: tokio::sync::Mutex<()>,
    nearby:nearby::Nearby,
    nearby_peers:Mutex<HashMap<[u8;32],String>>,
    revoke_lock: tokio::sync::Mutex<()>,
    audit: Arc<Mutex<Audit>>,
    pub remotes: remote_chats::RemoteChats,
    pub(crate) pace: files::WritePace,
    pub(crate) handoffs: std::sync::Mutex<handoffs::Store>,
    pub writes: local_host::SharedWrites,
    pub asks: asks::AskQueue,
    pub(crate) terms: terms::SharedTerms,
    attachments: tokio::sync::Mutex<HashMap<(String,String),tokio::task::AbortHandle>>,
    stopping: tokio::sync::watch::Sender<bool>,
    /// Counts the grants this owner changed, so a computer that is connected hears of its own at once.
    grants_changed: tokio::sync::watch::Sender<u64>,
    pub state: AppState,
}

impl Computers {
    pub fn open(state: AppState, settings: LinkSettings) -> Result<Arc<Self>, String> {
        let directory = state.config().state_dir.join("link");
        let identity = Identity::load_or_create(&directory).map_err(|error| format!("linked-computer identity: {error}"))?;
        let certificate = IdentityCertificate::for_identity(&identity).map_err(|error| format!("linked-computer certificate: {error}"))?;
        let store = ComputerStore::load(directory.join("computers.json")).map_err(|error| format!("linked-computer store: {error}"))?;
        let audit = Audit::open(&directory).map_err(|error| format!("linked-computer audit: {error}"))?;
        let transport_audit = Arc::new(Mutex::new(audit));
        let this = Arc::new_cyclic(|weak| {
            let host: Arc<dyn PeerHost> = Arc::new(ComputerPeerHost(weak.clone()));
            let manager = LinkManager::with_peer_host(identity, certificate, host).with_config(ManagerConfig { reconnect: ReconnectIntervals { initial: Duration::from_millis(200), maximum: Duration::from_secs(1), ..Default::default() }, redeem_audit: Some({ let audit = transport_audit.clone(); Arc::new(move |event| audit.lock().expect("audit lock poisoned").record_best_effort(event)) }), ..Default::default() });
            let (stopping, _) = tokio::sync::watch::channel(false);
            Self { settings: settings.clone(), owner_name: Mutex::new(settings.name), manager: Arc::new(manager), store: Mutex::new(store), pairing: Mutex::new(None), outbound_pairing: tokio::sync::Mutex::new(()), nearby:nearby::Nearby::new(Arc::new(awui_link::discovery::Probes(vec![Arc::new(TailscaleProbe::default()),Arc::new(MdnsProbe)])),Box::new(MdnsService)),nearby_peers:Mutex::new(HashMap::new()), revoke_lock: tokio::sync::Mutex::new(()), audit: transport_audit, remotes: remote_chats::RemoteChats::new(), pace: Default::default(), handoffs: Default::default(), writes: Default::default(), asks: Default::default(), attachments: tokio::sync::Mutex::new(HashMap::new()), terms: terms::shared(state.terminals().clone()), stopping, grants_changed: tokio::sync::watch::channel(0).0, state }
        });
        for record in store_records(&this) { this.install(&record); }
        Ok(this)
    }

    fn install(&self, record: &ComputerRecord) {
        if record.revoked || record.paused { return; }
        let addresses = record_addresses(record).into_iter().filter_map(|address| address.parse().ok()).collect::<Vec<_>>();
        // Inbound trust does not require an outbound address: a joining laptop may never be dialable.
        let mut computer = PeerComputer::new(self.manager.fingerprint(), addresses.first().copied().unwrap_or_else(||"127.0.0.1:0".parse().expect("loopback placeholder")));
        computer.id = record.fingerprint.clone(); computer.name = record.name.clone(); computer.addresses = addresses;
        self.manager.add_computer(computer);
    }

    pub async fn start(self: &Arc<Self>) -> Result<(), String> {
        if !self.records().is_empty() { self.manager.listen(self.settings.socket).await.map_err(|error| format!("linked-computer listener: {error}"))?; }
        self.manager.start().await;
        self.spawn_overview_loop();
        self.spawn_handoff_sweep();
        self.spawn_terminal_reaper();
        Ok(())
    }

    pub async fn drain(&self) {
        self.stopping.send_replace(true);
        self.shutdown_terminals();
        let store=self.handoffs.lock().unwrap_or_else(|error|error.into_inner()).clone();
        let _ = store.sweep(&self.state.config().state_dir, now_ms(), awui_core::bundle::DEFAULT_KEEP_MS).await;
        self.pairing_lock().take();
        self.manager.pairing_window().close();
        self.remotes.stop().await;
        for (_,task) in self.attachments.lock().await.drain() { task.abort(); }
        self.manager.stop().await;
    }

    pub fn replace_discovery(&self,discovery:Arc<dyn awui_link::discovery::Discovery>){*self.nearby.discovery.write().expect("nearby discovery lock poisoned")=discovery;}
    fn pairing_lock(&self) -> std::sync::MutexGuard<'_, Option<PairingState>> { self.pairing.lock().expect("pairing lock poisoned") }
    fn pairing(&self) -> Option<PairingView> { self.pairing_lock().as_ref().and_then(|pairing| pairing.code()).map(|code| PairingView { expires_at: code.expires_at }) }
    fn update_pairing_window(&self) {
        let now_open = self.pairing_lock().as_ref().is_some_and(|window| window.is_open(now_ms()));
        if now_open {self.manager.pairing_window().open();self.restart_advertisement();}else {self.manager.pairing_window().close();self.nearby.advertisement.lock().expect("nearby advertisement lock poisoned").take();self.nearby.incoming.lock().expect("nearby incoming lock poisoned").clear();}
    }
    fn restart_advertisement(&self) {
        let Some(address)=self.manager.address()else{return};
        if self.settings.reachable_on.as_deref()!=Some("network") {return}
        match self.nearby.advertiser.register(&self.owner_name(),&self.local_fingerprint(),address){
            Ok(guard)=>{*self.nearby.advertisement.lock().expect("nearby advertisement lock poisoned")=Some(guard)},
            Err(error)=>self.record(AuditEvent::new("link.discovery").outcome("error").detail(error.to_string())),
        }
    }
    async fn open_pairing(self:&Arc<Self>, grant: Grant, ttl: Option<u64>) -> Result<PairingResponse, ComputerError> {
        if self.pairing_lock().is_some() { return Err(ComputerError::new(StatusCode::CONFLICT,"pairing_open","Close the current linking code before making another")); }
        self.ensure_listener().await?;
        let mut pairing=self.pairing_lock();
        if pairing.is_some() { return Err(ComputerError::new(StatusCode::CONFLICT,"pairing_open","Close the current linking code before making another")); }
        let address = self.manager.address().ok_or_else(|| ComputerError::new(StatusCode::CONFLICT,"link_offline","The linked-computer listener is not running"))?;
        let ttl = ttl.unwrap_or(600);
        if !(30..=86_400).contains(&ttl) { return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_pairing","The linking code lifetime must be between 30 seconds and 24 hours")); }
        let code = LinkCode::mint(self.owner_name.lock().expect("owner name lock poisoned").clone(), computer_fingerprint(self.manager.as_ref()), vec![address.to_string()], now_ms()+(ttl*1000) as i64).map_err(|_| ComputerError::new(StatusCode::BAD_REQUEST,"invalid_pairing","The linking settings cannot make a valid code"))?;
        let response = PairingResponse { code: code.encoded(), expires_at: code.expires_at, qr_png: None };
        *pairing=Some(PairingState::open(code,grant.clone()));
        drop(pairing); self.update_pairing_window();
        self.record(AuditEvent::new("link.code").outcome("allow"));
        Ok(response)
    }

    async fn link_by_code(self: &Arc<Self>, text: &str) -> Result<Computer, ComputerError> {
        let code = LinkCode::parse(text).map_err(|_| ComputerError::new(StatusCode::BAD_REQUEST,"invalid_code","The linking code is malformed or unsupported"))?;
        if code.expires_at <= now_ms() { return Err(ComputerError::new(StatusCode::GONE,"code_expired","The linking code has expired")); }
        let expected = awui_link::manager::parse_fingerprint(&code.fingerprint).ok_or_else(|| ComputerError::new(StatusCode::BAD_REQUEST,"invalid_code","The linking code's identity is malformed"))?;
        if expected == self.manager.fingerprint() { return Err(ComputerError::new(StatusCode::CONFLICT,"already_linked","A computer cannot link to itself")); }
        let addresses = code.addresses.iter().map(|address| address.parse::<SocketAddr>().map_err(|_| ComputerError::new(StatusCode::BAD_REQUEST,"invalid_code","The linking code has an unreachable address"))).collect::<Result<Vec<_>,_>>()?;
        if addresses.is_empty() { return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_code","The linking code has no addresses")); }
        if self.store.lock().expect("computer store lock poisoned").by_fingerprint(&code.fingerprint).is_some() { return Err(ComputerError::new(StatusCode::CONFLICT,"already_linked","This computer is already linked; unlink it before redeeming another code")); }
        // This is an owner action, not permission for an arbitrary background pairing dial.
        let _attempt = self.outbound_pairing.lock().await;
        self.manager.pairing_window().open();
        let mut last_error: Option<String> = None;
        for address in addresses {
            match self.manager.dial_pairing(address).await {
                Ok((rpc,peer)) => {
                    if peer != expected { self.manager.pairing_window().close(); rpc.close(awui_link::rpc::CloseReason::Closed); self.manager.remove_computer(&code.fingerprint); return Err(ComputerError::new(StatusCode::FORBIDDEN,"identity_changed","The computer's identity does not match the linking code")); }
                    let response = match rpc.redeem_proof(code.secret()) {
                        Ok(proof) => rpc.request_typed::<_,LinkRedeemResponse>(LinkMethod::LinkRedeem,&proof).await.map_err(awui_link::rpc::RpcError::from),
                        Err(error) => Err(error.into()),
                    };
                    match response {
                        Ok(reply) => {
                            let record = ComputerRecord { id: code.fingerprint.clone(), name: code.name.clone(), fingerprint: code.fingerprint.clone(), grant: run_joiner_grant(), created_at: now_ms()/1000, last_seen: Some(now_ms()/1000), revoked: false, paused: false, addresses: vec![address.to_string()], outbound_grant: Some(reply.grants_to_you.into()), outbound_limit: None };
                            self.manager.pairing_window().close();
                            self.insert(record.clone())?;
                            if let Some(service)=self.state.orchestration(){service.attach_computers(self);}
                            self.install(&record);
                            // The pairing-only transport cannot become an ordinary pinned session.
                            // Establish that explicitly once; thereafter the manager owns backoff and duplicate direction.
                            if let Err(error) = self.manager.dial_once(address).await {
                                self.record(AuditEvent::new("link.connect").computer(code.fingerprint.clone()).outcome("error").detail(error.to_string()));
                                self.manager.start().await;
                            }
                            self.record(AuditEvent::new("link.pin").computer(code.fingerprint.clone()).outcome("allow"));
                            return self.view(&record);
                        }
                        Err(error) => { last_error=Some(error.to_string()); }
                    }
                }
                Err(error) => { last_error=Some(error.to_string()); }
            }
        }
        self.manager.pairing_window().close();
        self.manager.remove_computer(&code.fingerprint);
        self.record(AuditEvent::new("link.redeem").computer(code.fingerprint.clone()).outcome("deny"));
        let _=last_error; // Transport errors contain no code or credential; give the owner one stable refusal.
        Err(ComputerError::new(StatusCode::UNPROCESSABLE_ENTITY,"link_refused","The computer refused this linking code, or its code has already been used"))
    }

    fn insert(&self, record: ComputerRecord) -> Result<(),ComputerError> {
        if self.store.lock().expect("computer store lock poisoned").records().iter().any(|known| known.fingerprint==record.fingerprint) { return Err(ComputerError::new(StatusCode::CONFLICT,"already_linked","This computer is already linked; unlink it before redeeming another code")); }
        self.store.lock().expect("computer store lock poisoned").insert(NewComputer { id: record.id.clone(), name: record.name.clone(), fingerprint: record.fingerprint.clone(), grant: record.grant.clone(), created_at: record.created_at, paused: record.paused, addresses: record.addresses.clone(), outbound_grant: record.outbound_grant.clone() }).map(|_|()).map_err(store_error)
    }

    fn connection(&self, fingerprint: &str) -> Result<Arc<RpcConnection>,ComputerError> {

        self.manager.connection(fingerprint).ok_or_else(|| ComputerError::new(StatusCode::SERVICE_UNAVAILABLE,"computer_offline","The linked computer is offline"))
    }

    pub async fn call<P: Serialize,R:DeserializeOwned>(&self, id: &str, method: LinkMethod, params: &P) -> Result<R,ComputerError> {
        self.held_back(id,method)?;
        let rpc=self.connection(id)?;
        let request=rpc.request_typed(method,params);
        timeout_call(request).await
    }

    /// Refuse what this side's owner holds this computer back from doing on another. The other computer checks its own
    /// grant whatever happens here; this is the one place for the limit, so no route can miss it. Ending what is
    /// already running there always goes through: a lower limit must not strand a task, a terminal or an upload.
    pub(crate) fn held_back(&self,id:&str,method:LinkMethod)->Result<(),ComputerError>{
        if matches!(method,LinkMethod::TaskCancel|LinkMethod::TermClose|LinkMethod::TermDetach|LinkMethod::SessionDetach|LinkMethod::HandoffAbort){return Ok(());}
        let Some(record)=self.local_record(id)else{return Ok(())};
        let Some(limit)=record.outbound_limit else{return Ok(())};
        if method.capability().is_none_or(|capability|Grant::new(limit).allows(capability)){return Ok(());}
        Err(ComputerError::new(StatusCode::FORBIDDEN,"held_back",format!("Settings → Computers holds this computer back from doing that on {}",record.name)))
    }

    pub fn local_fingerprint(&self) -> String { computer_fingerprint(self.manager.as_ref()) }
    pub fn local_record(&self, fingerprint: &str) -> Option<ComputerRecord> { self.store.lock().expect("computer store lock poisoned").by_fingerprint(fingerprint).cloned() }
    pub fn record_remote(&self, id: &str) -> Result<ComputerRecord,ComputerError> {
        let record = self.records().into_iter().find(|record| public_id(record)==id || record.fingerprint==id).ok_or_else(not_found)?;
        if record.paused || record.outbound().is_some_and(|grant|!grant.allows(Capability::SessionsRead)) { return Err(ComputerError::new(StatusCode::FORBIDDEN,"sessions_not_granted","This linked computer does not allow session reads")); }
        Ok(record)
    }
    pub fn records(&self) -> Vec<ComputerRecord> { self.store.lock().expect("computer store lock poisoned").records().to_vec() }
    pub fn computer_info(&self, id: &str) -> Option<ComputerInfo> {
        let record=self.local_record(id)?;
        let state=self.state_of(&record);
        Some(ComputerInfo { id: public_id(&record), name: record.name, state })
    }
    fn state_of(&self, record: &ComputerRecord) -> ComputerState {
        if record.paused { ComputerState::Paused } else if self.manager.is_online(&record.fingerprint) { ComputerState::Online } else { ComputerState::Offline }
    }
    fn owner_name(&self) -> String { self.owner_name.lock().expect("owner name lock poisoned").clone() }
    async fn ensure_listener(self:&Arc<Self>) -> Result<(),ComputerError> {
        if self.manager.address().is_some() { return Ok(()); }
        self.manager.listen(self.settings.socket).await.map_err(|_|ComputerError::new(StatusCode::SERVICE_UNAVAILABLE,"link_offline","The linked-computer listener could not start"))?;
        Ok(())
    }
    async fn retire_listener_if_unused(&self) {
        if self.records().is_empty() && self.pairing_lock().is_none() { self.manager.stop_listener().await; }
    }
    fn self_view(&self) -> SelfComputer { SelfComputer { enabled: self.settings.enabled, name: self.owner_name.lock().expect("owner name lock poisoned").clone(), reachable_on: self.settings.reachable_on.clone(), port: self.settings.socket.port(), fingerprint: computer_fingerprint(self.manager.as_ref()), address: self.manager.address().map(|address|address.to_string()) } }
    pub fn view(&self, record: &ComputerRecord) -> Result<Computer,ComputerError> { Ok(Computer { id: public_id(record), name: record.name.clone(), nickname: None, state: self.state_of(record), grant: GrantDto::from(record.grant.clone()), outbound_grant: record.outbound().map(GrantDto::from).unwrap_or_default(), outbound_offer: record.outbound_grant.as_ref().map(|grant|grant.level), outbound_limit: record.outbound_limit, paused: record.paused, created_at: record.created_at, last_seen: record.last_seen, addresses: record_addresses(record), extra: Default::default() }) }
    fn views(&self) -> Vec<Computer> { self.records().iter().filter_map(|record|self.view(record).ok()).collect() }
    /// Full fingerprints stay on link calls; HTTP uses short collison-checked ids.
    pub fn resolve_remote(&self,id:&str)->Result<String,ComputerError>{let records=self.records();let matches=records.iter().filter(|record|record.fingerprint==id||record.fingerprint.starts_with(id)).collect::<Vec<_>>();if matches.len()!=1{return Err(not_found())}Ok(matches[0].fingerprint.clone())}
    fn record(&self, event: AuditEvent) { self.audit.lock().expect("audit lock poisoned").record_best_effort(event); }

    fn patch(self: &Arc<Self>, id: &str, patch: ComputerPatch) -> Result<Computer,ComputerError> {
        let fingerprint=self.find_id(id)?;
        let mut store=self.store.lock().expect("computer store lock poisoned");
        let old=store.get(&fingerprint).cloned().ok_or_else(not_found)?;
        let limit=patch.outbound_limit.unwrap_or(old.outbound_limit);
        if limit==Some(Level::NotAllowed) {return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_limit","Pause the computer to stop using it from here"));}
        let name=patch.nickname.or(patch.name).unwrap_or(old.name.clone());
        validate_name(&name)?;
        let grant=if let Some(update)=patch.grant { updated_grant(old.grant.clone(),update,&self.state)? } else {old.grant.clone()};
        let paused=patch.paused.unwrap_or(old.paused);
        store.update(&fingerprint, name, grant, paused, limit).map_err(store_error)?;
        let record=store.get(&fingerprint).cloned().ok_or_else(not_found)?;
        drop(store);
        if paused { self.manager.remove_computer(&fingerprint); } else { self.manager.connection(&fingerprint); self.install(&record); }
        // Pausing closed the link and forgot its dialer, so resuming has to start it again.
        if old.paused && !paused { self.manager.reconnect(&fingerprint); }
        if record.grant!=old.grant { self.grants_changed.send_modify(|changes|*changes+=1); }
        if record.outbound_limit!=old.outbound_limit { self.outbound_changed(&fingerprint); }
        self.view(&record)
    }

    /// Take what the other computer says this one may do there, and catch up with it when that is news.
    fn learn_grant(self:&Arc<Self>,id:&str,grant:awui_link::protocol::LinkGrant) {
        let learned=self.store.lock().expect("computer store lock poisoned").learn_outbound(id,grant.into());
        match learned {
            Ok(true)=>{self.record(AuditEvent::new("link.grant").computer(id).outcome("done"));self.outbound_changed(id);}
            Ok(false)=>{}
            Err(error)=>self.record(AuditEvent::new("link.grant").computer(id).outcome("error").detail(error.to_string())),
        }
    }
    /// What this computer may do on another one changed. Agents may now have it to delegate to, the clients list its
    /// sessions again, and a chat open from it learns whether it can be written to.
    fn outbound_changed(self:&Arc<Self>,id:&str) {
        if let Some(service)=self.state.orchestration(){service.attach_computers(self);}
        let (this,id)=(self.clone(),id.to_string());
        tokio::spawn(async move {sessions_merge::list_again(&this).await;this.remotes.refresh_computer(&this,&id).await;});
    }

    async fn unlink(&self, id: &str) -> Result<(),ComputerError> {
        let _guard=self.revoke_lock.lock().await;
        let fingerprint=self.find_id(id)?;
        if let Ok(rpc)=self.connection(&fingerprint) { let result:Result<EmptyResponse,_>=rpc.request_typed(LinkMethod::LinkRevoke,&EmptyRequest{}).await; if let Err(error)=result { self.record(AuditEvent::new("link.revoke").computer(fingerprint.clone()).outcome("error").detail(error.to_string())); } }
        self.manager.remove_computer(&fingerprint);
        self.store.lock().expect("computer store lock poisoned").unlink(&fingerprint).map_err(store_error)?;
        self.remotes.remove_computer(&fingerprint).await;
        self.retire_listener_if_unused().await;
        self.record(AuditEvent::new("link.revoke").outcome("done"));
        Ok(())
    }

    fn find_id(&self, id: &str) -> Result<String,ComputerError> {
        if awui_link::manager::parse_fingerprint(id).is_some() { return Ok(id.into()); }
        self.records().into_iter().find(|record|public_id(record)==id || record.id==id).map(|record|record.fingerprint).ok_or_else(not_found)
    }
    fn record_by_id(&self,id:&str)->Result<ComputerRecord,ComputerError> { self.local_record(&self.find_id(id)?).ok_or_else(not_found) }

    fn spawn_overview_loop(self: &Arc<Self>) {
        // Every online computer gets its own independent, reconnecting metadata subscription.
        let this=self.clone(); let mut stopping=self.stopping.subscribe();
        tokio::spawn(async move {
            let mut known=HashMap::<String,tokio::task::JoinHandle<()>>::new();
            loop {
                let active=this.records().into_iter().map(|record|record.fingerprint).collect::<Vec<_>>();
                for id in active { if !known.contains_key(&id) { known.insert(id.clone(),this.spawn_overview_for(id)); } }
                let live=known.keys().cloned().collect::<Vec<_>>();
                for id in live { if known.get(&id).is_some_and(|task|task.is_finished()) { known.remove(&id); } }
                tokio::select! { _=tokio::time::sleep(Duration::from_millis(500))=>{}, _=stopping.changed()=>{if *stopping.borrow(){break;}} }
            }
            for (_,task) in known { task.abort(); }
        });
    }
    fn spawn_terminal_reaper(self: &Arc<Self>) {
        let this = self.clone();
        tokio::spawn(async move {
            let mut stopping = this.stopping.subscribe();
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(60)) => this.reap_terminals_now(),
                    _ = stopping.changed() => { if *stopping.borrow() { break; } }
                }
            }
        });
    }
    fn spawn_handoff_sweep(self:&Arc<Self>) {
        let this=self.clone();
        tokio::spawn(async move {
            let mut stopping=this.stopping.subscribe();
            loop {
                let now=now_ms();
                let store=this.handoffs.lock().unwrap_or_else(|error|error.into_inner()).clone();
                store.reap_now().await;
                let _ = store.sweep(&this.state.config().state_dir, now, awui_core::bundle::DEFAULT_KEEP_MS).await;
                tokio::select!{_=tokio::time::sleep(Duration::from_secs(60))=>{},_=stopping.changed()=>{if *stopping.borrow(){break;}}}
            }
        });
    }
    fn spawn_overview_for(self:&Arc<Self>,id:String)->tokio::task::JoinHandle<()> {
        let this=self.clone();
        tokio::spawn(async move {
            let mut stopping=this.stopping.subscribe();
            loop {
                if this.local_record(&id).is_none(){break;}
                let rpc=match this.connection(&id) {Ok(rpc)=>rpc,Err(_)=>{tokio::select!{_=tokio::time::sleep(Duration::from_millis(250))=>{},_=stopping.changed()=>{if *stopping.borrow(){break;}}}continue;}};
                this.learn_name(&id,&rpc).await;
                // Named by the computer that sends it, then the one it is for, as `subscribe_overview` names it there.
                let stream=format!("overview:{}:{}",id,computer_fingerprint(this.manager.as_ref()));
                let receiver=rpc.subscribe(&stream);
                let guard=match rpc.open_stream(stream) {Ok(guard)=>guard,Err(_)=>{tokio::time::sleep(Duration::from_millis(250)).await;continue;}};
                let request=rpc.request_typed::<_,OverviewSubscribeResponse>(LinkMethod::OverviewSubscribe,&EmptyRequest{});
                let response=match timeout_call(request).await {Ok(response)=>response,Err(_)=>{drop(guard);tokio::time::sleep(Duration::from_millis(250)).await;continue;}};
                if let Some(grant)=response.grant {this.learn_grant(&id,grant);}
                sessions_merge::accept_overview(&this,&id,response.replayed).await;
                let _=this.forward_overview(&id,&rpc,receiver,guard).await;
                tokio::select!{_=tokio::time::sleep(Duration::from_millis(250))=>{},_=stopping.changed()=>{if *stopping.borrow(){break;}}}
            }
        })
    }
    /// A redeemed code says which key joined, not what that computer is called, so its name is asked for over the
    /// link it then opens. Links made before this carry this computer's own name instead: those are asked too.
    /// Any other name is the owner's own choice, or was in the code, and stays.
    async fn learn_name(&self,id:&str,rpc:&Arc<RpcConnection>) {
        let own=self.owner_name();
        let unnamed=|name:&str|name==UNNAMED_COMPUTER||name==own;
        if !self.local_record(id).is_some_and(|record|unnamed(&record.name)) {return;}
        let Ok(info)=timeout_call(rpc.request_typed::<_,awui_link::protocol::LinkInfo>(LinkMethod::LinkInfo,&EmptyRequest{})).await else{return};
        if info.name==own||validate_name(&info.name).is_err() {return;}
        let mut store=self.store.lock().expect("computer store lock poisoned");
        // Read again under the lock: the owner may have named it while the other computer answered.
        if store.get(id).is_some_and(|record|unnamed(&record.name)) {let _=store.rename(id,info.name);}
    }
    async fn forward_overview(self:&Arc<Self>,id:&str,rpc:&Arc<RpcConnection>,mut receiver:tokio::sync::mpsc::Receiver<(u64,Value)>,guard:awui_link::rpc::PushStream)->Result<(),()> {
        let mut stopping=self.stopping.subscribe(); let mut closed=rpc.subscribe_closed();
        loop { tokio::select! {
            event=receiver.recv()=>{let Some((_seq,payload))=event else{return Err(())};
                if let Ok(OverviewNotice::GrantChanged{grant})=serde_json::from_value(payload.clone()){self.learn_grant(id,grant);continue;}
                let overview:OverviewEvent=serde_json::from_value(payload).map_err(|_|())?;sessions_merge::accept_overview(self,id,vec![overview]).await;},
            _=closed.changed()=>{return Err(())},
            _=stopping.changed()=>{drop(guard);return Ok(())},
        } }
    }
}

/// What the computer that minted a code calls the one that redeemed it, until `learn_name` has asked it.
const UNNAMED_COMPUTER: &str = "Linked computer";

fn run_joiner_grant() -> Grant { let mut grant=Grant::new(Level::SeeSessions);grant.folders=Vec::new();grant }

struct ComputerPeerHost(std::sync::Weak<Computers>);
impl ComputerPeerHost {
    fn service(&self)->Result<Arc<Computers>,LinkError>{self.0.upgrade().ok_or_else(||LinkError::new(ErrorCode::Cancelled,"the computer service is stopped"))}
    fn grant(service:&Arc<Computers>,peer:[u8;32])->Result<Grant,LinkError>{
        let fp=Fingerprint(peer).to_hex();let store=service.store.lock().expect("computer store lock poisoned");let record=store.by_fingerprint(&fp).ok_or_else(||LinkError::new(ErrorCode::NotLinked,"This computer is not linked"))?;
        if record.revoked || record.paused {return Err(LinkError::new(ErrorCode::Forbidden,"This computer is paused or unlinked"));}
        Ok(record.grant.clone())
    }

    /// Ask the viewer to replace its transcript when the source dropped a delta or a frame is too large.
    fn history_reset() -> Value { json!({"disposed":true,"reason":"Refresh this linked chat from its target history"}) }
    fn current_chat_projection(service:&Arc<Computers>,peer:[u8;32],session_id:&str)->Result<Grant,LinkError>{
        let grant=Self::grant(service,peer)?;
        let host=local_host::LocalComputerHost::named(service.state.clone(),grant.clone(),"attachment");
        let chat=host.state.chats().list().into_iter().find(|chat|chat.session_id().as_deref()==Some(session_id)).ok_or_else(||LinkError::new(ErrorCode::NotFound,"The attached session is no longer live"))?;
        if !host.visible_chat(&chat){return Err(LinkError::new(ErrorCode::Forbidden,"The current grant no longer allows this session"));}
        Ok(grant)
    }
    async fn current_task_projection(service:&Arc<Computers>,peer:[u8;32],task_id:&str,_session_id:&str)->Result<Grant,LinkError>{
        let grant=Self::grant(service,peer)?;
        if !grant.allows(Capability::TaskRun){return Err(LinkError::new(ErrorCode::Forbidden,"This computer's grant does not allow task.run"));}
        let host=local_host::LocalComputerHost::named(service.state.clone(),grant.clone(),"task attachment").with_caller(Fingerprint(peer).to_hex());
        let session=host.task_attachment(task_id).await?;
        // The returned id can be a target-side native alias of the caller's task id.
        // Ownership is checked there; only this task's current session may update the projection.
        Self::current_chat_projection(service,peer,&session)
    }
    fn hello(service:&Arc<Computers>,peer:[u8;32])->Result<LinkHelloResponse,LinkError>{
        if !service.pairing_lock().as_ref().is_some_and(|pairing|pairing.is_open(now_ms())) {return Err(LinkError::new(ErrorCode::NotLinked,"No linking window is open"));}
        service.nearby_peers.lock().expect("nearby peers lock poisoned").insert(peer,service.owner_name());
        Ok(LinkHelloResponse{name:service.owner_name(),fp:computer_fingerprint(service.manager.as_ref())})
    }
    async fn redeem(service:&Arc<Computers>,channel:awui_link::rpc::RedeemChannel)->Result<LinkRedeemResponse,LinkError>{
        let fp=Fingerprint(channel.peer()).to_hex();
        let redeemed={let mut pairing=service.pairing_lock();let Some(pairing)=pairing.as_mut()else{return Err(LinkError::new(ErrorCode::NotLinked,"The linking code is already closed"))};pairing.redeem_proof(&channel,now_ms())};
        let grant=match redeemed{Ok(grant)=>grant,Err(error)=>{service.update_pairing_window();return Err(LinkError::new(ErrorCode::Forbidden,error.to_string()));}};
        drop_grace(service);
        let record=ComputerRecord{id:fp.clone(),name:UNNAMED_COMPUTER.into(),fingerprint:fp.clone(),grant,created_at:now_ms()/1000,last_seen:None,revoked:false,paused:false,addresses:Vec::new(),outbound_grant:None,outbound_limit:None};
        service.insert(record.clone()).map_err(|error|LinkError::new(ErrorCode::Conflict,error.message))?;
        service.install(&record);
        {
            let mut store=service.store.lock().expect("computer store lock poisoned");
            store.update_from_peer(&fp,UNNAMED_COMPUTER.into(),record.grant.clone(),Some(run_joiner_grant())).map_err(store_error).map_err(|error|LinkError::new(ErrorCode::InternalError,error.message))?;
        }
        service.record(AuditEvent::new("link.redeem").computer(fp).outcome("allow"));
        Ok(LinkRedeemResponse{name:service.owner_name(),grants_to_you:record.grant.into()})
    }
}
impl PeerHost for ComputerPeerHost {
    fn redeem(&self,channel:awui_link::rpc::RedeemChannel)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {
        let this=self.0.clone();Box::pin(async move {let service=ComputerPeerHost(this).service()?;let peer=channel.peer();let result=Self::redeem(&service,channel).await?;serde_json::to_value(result).map_err(internal).inspect_err(|_|{service.record(AuditEvent::new("link.redeem").computer(Fingerprint(peer).to_hex()).outcome("deny").detail("could not encode redemption"));})})
    }
    fn nearby_request(&self,peer:[u8;32],params:Value,rpc:Arc<RpcConnection>)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {
        let service=self.service();Box::pin(async move {Computers::incoming(service?,peer,rpc,params).await})
    }
    fn supports_nearby(&self)->bool { true }
    fn call(&self,peer:[u8;32],method:LinkMethod,params:Value)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {self.call_id(peer,method,params,u64::MAX)}
    fn call_id(&self,peer:[u8;32],method:LinkMethod,params:Value,id:u64)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {        let this=self.0.clone();Box::pin(async move {
            let service=ComputerPeerHost(this).service()?;
            match method {
                LinkMethod::LinkHello=>return serde_json::to_value(Self::hello(&service, peer)?).map_err(internal),
                LinkMethod::LinkRedeem=>return Err(LinkError::new(ErrorCode::InvalidParams,"The redemption must be verified on its TLS channel")),
                LinkMethod::LinkRequest=>return Err(LinkError::new(ErrorCode::Unsupported,"Nearby linking is implemented in a later package")),
                LinkMethod::LinkRevoke=>{
                    let fp=Fingerprint(peer).to_hex();
                    service.manager.remove_computer(&fp);
                    service.store.lock().expect("computer store lock poisoned").unlink(&fp).ok();
                    service.remotes.remove_computer(&fp).await;
                    service.record(AuditEvent::new("link.revoke").computer(fp).outcome("done"));
                    return serde_json::to_value(EmptyResponse{}).map_err(internal);
                }
                _=>{}
            }
            let grant=Self::grant(&service,peer)?;
            if let Some(cap)=method.capability()&&!grant.allows(cap){return Err(LinkError::new(ErrorCode::Forbidden,"This computer's grant does not allow this call"));}
            let host=local_host::LocalComputerHost::named(service.state.clone(),grant,service.owner_name()).with_caller(Fingerprint(peer).to_hex());
            awui_link::rpc::dispatch_local(&host,method,params,id).await
        })
    }
    fn nearby_decision(&self,peer:[u8;32],request:LinkApprovalsRequest)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {
        let this=self.0.clone();Box::pin(async move {
            let service=ComputerPeerHost(this).service()?;
            let fp=Fingerprint(peer).to_hex();
            let pending=service.nearby.outgoing.lock().expect("nearby outgoing lock poisoned").get(&peer).cloned();
            let Some(pending)=pending else {return Err(LinkError::new(ErrorCode::NotFound,"No nearby request is waiting for this decision"))};
            let words=awui_link::pairing::sas_words(&service.manager.fingerprint(),&peer);
            if request.words!=words {return Err(LinkError::new(ErrorCode::Forbidden,"comparison words differ"))}
            if request.grant.level==Level::NotAllowed {
                service.nearby.outgoing.lock().expect("nearby outgoing lock poisoned").remove(&peer);
                service.manager.retire_nearby(&pending.rpc);pending.rpc.close(awui_link::rpc::CloseReason::Closed);service.manager.pairing_window().close();service.manager.clear_nearby_permissions();
                return serde_json::to_value(EmptyResponse{}).map_err(internal)
            }
            if pending.rpc.is_closed(){return Err(LinkError::new(ErrorCode::NotLinked,"The original nearby request is closed"));}
            service.manager.approve_nearby(&pending.rpc)?;
            service.manager.promote_nearby(&pending.rpc)?;
            service.manager.pairing_window().close();service.manager.clear_nearby_permissions();
            let record=ComputerRecord{id:fp.clone(),name:pending.name.clone(),fingerprint:fp.clone(),grant:run_joiner_grant(),created_at:now_ms()/1000,last_seen:None,revoked:false,paused:false,addresses:Vec::new(),outbound_grant:Some(request.grant.into()),outbound_limit:None};
            service.insert(record.clone()).map_err(|e|LinkError::new(ErrorCode::Conflict,e.message))?;
            service.install(&record);
            if let Some(pending)=service.nearby.outgoing.lock().expect("nearby outgoing lock poisoned").remove(&peer){service.manager.retire_nearby(&pending.rpc);service.manager.clear_nearby_permissions();}
            Ok(serde_json::to_value(EmptyResponse{}).map_err(internal)?)
        })
    }
    /// Relay ordinary incremental events; reset through bounded history instead of sending an
    /// unbounded target snapshot. The target remains the only transcript writer.
    fn attach_chat(&self,peer:[u8;32],session_id:String,after_seq:Option<u64>,stream:Option<String>,rpc:Arc<RpcConnection>)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {
        let weak=self.0.clone();Box::pin(async move{
            let service=ComputerPeerHost(weak).service()?;let grant=Self::grant(&service,peer)?;
            if !grant.allows(Capability::SessionsRead){return Err(LinkError::new(ErrorCode::Forbidden,"This computer's grant does not allow sessions.read"));}
            let host=local_host::LocalComputerHost::named(service.state.clone(),grant.clone(),service.owner_name());
            let attachment=host.attach_stream(SessionAttachRequest{session_id:session_id.clone(),after_seq,stream:None}).await?;
            let current_grant=Arc::new(std::sync::RwLock::new(grant));
            let attachment=host.project_attachment_with_grant(attachment,current_grant.clone(),false)?;
            let response=serde_json::to_value(&attachment.response).map_err(internal)?;
            let stream=stream.ok_or_else(||LinkError::new(ErrorCode::InvalidParams,"The attach request needs a stream identifier"))?;
            if stream.len()>512 || (!stream.starts_with("chat:") && !stream.starts_with("task:")) { return Err(LinkError::new(ErrorCode::InvalidParams,"The stream identifier is invalid")); }
            let guard=rpc.open_stream(stream.clone()).map_err(|_|LinkError::new(ErrorCode::Busy,"Too many live linked chats"))?;
            for frame in &attachment.replay {RpcConnection::validate_push(&stream,frame.id,&frame.event)?;rpc.push(stream.clone(),frame.id,frame.event.clone()).await.map_err(|_|LinkError::new(ErrorCode::InternalError,"Could not publish a replay frame"))?;}
            let remote=attachment.response.remote_chat_id.clone();let session_id=attachment.session_id.clone().unwrap_or(session_id);let mut live=attachment.live;let task_service=service.clone();let key=session_id.clone();
            let task=tokio::spawn(async move{let _guard=guard;loop{
                let (seq,event)=match live.recv().await {
                    Ok(frame)=>(frame.id,frame.event().clone()),
                    // A reset asks the viewer for bounded target history. Fabricating a snapshot
                    // here would pair an event cursor with items from a different point in time.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>{
                        let Some(chat)=task_service.state.chats().get(&remote)else{break};
                        let cursor=chat.snapshot().get("lastEventId").and_then(Value::as_u64).unwrap_or(0);
                        (cursor.saturating_add(1),Self::history_reset())
                    },
                    Err(tokio::sync::broadcast::error::RecvError::Closed)=>break,
                };
                let Ok(grant)=Self::current_chat_projection(&task_service,peer,&session_id)else{break};
                *current_grant.write().unwrap_or_else(|error|error.into_inner())=grant;
                let payload=match (attachment.project)(event) {
                    Ok(Some(payload))=>payload,Ok(None)=>continue,
                    Err(error) if matches!(error.code,ErrorCode::Forbidden|ErrorCode::NotLinked|ErrorCode::NotFound)=>break,
                    Err(_)=>Self::history_reset(),
                };
                if rpc.push(stream.clone(),seq,payload).await.is_err(){break;}
            }host.session_detach(SessionDetachRequest{remote_chat_id:remote}).await.ok();});
            let mut slots=service.attachments.lock().await;
            if let Some(previous)=slots.insert((Fingerprint(peer).to_hex(),key),task.abort_handle()){previous.abort();}
            Ok(response)
        })
    }
    fn attach_task(&self,peer:[u8;32],task_id:String,after_seq:Option<u64>,stream:Option<String>,rpc:Arc<RpcConnection>)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {
        let weak=self.0.clone();Box::pin(async move{
            let service=ComputerPeerHost(weak).service()?;let grant=Self::grant(&service,peer)?;
            if !grant.allows(Capability::TaskRun){return Err(LinkError::new(ErrorCode::Forbidden,"This computer's grant does not allow task.run"));}
            let host=local_host::LocalComputerHost::named(service.state.clone(),grant.clone(),service.owner_name()).with_caller(Fingerprint(peer).to_hex());
            let session=host.task_attachment(&task_id).await?;
            let attachment=host.attach_stream(SessionAttachRequest{session_id:session.clone(),after_seq,stream:None}).await?;
            let current_grant=Arc::new(std::sync::RwLock::new(grant));
            let attachment=host.project_attachment_with_grant(attachment,current_grant.clone(),true)?;
            let response=serde_json::to_value(&attachment.response).map_err(internal)?;
            let stream=stream.ok_or_else(||LinkError::new(ErrorCode::InvalidParams,"The attach request needs a stream identifier"))?;
            if stream.len()>512||!stream.starts_with("task:"){return Err(LinkError::new(ErrorCode::InvalidParams,"The stream identifier is invalid"));}
            let guard=rpc.open_stream(stream.clone()).map_err(|_|LinkError::new(ErrorCode::Busy,"Too many linked task streams"))?;
            for frame in &attachment.replay {RpcConnection::validate_push(&stream,frame.id,&frame.event)?;rpc.push(stream.clone(),frame.id,frame.event.clone()).await.map_err(|_|LinkError::new(ErrorCode::InternalError,"Could not publish a task frame"))?;}
            let remote=attachment.response.remote_chat_id.clone();let session=attachment.session_id.clone().unwrap_or(session);let mut live=attachment.live;let key=task_id.clone();let task_service=service.clone();
            let forward=tokio::spawn(async move{let _guard=guard;loop{
                let (seq,event)=match live.recv().await {
                    Ok(frame)=>(frame.id,frame.event().clone()),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>{
                        let Some(chat)=task_service.state.chats().get(&remote)else{break};
                        let cursor=chat.snapshot().get("lastEventId").and_then(Value::as_u64).unwrap_or(0);
                        (cursor.saturating_add(1),Self::history_reset())
                    },
                    Err(tokio::sync::broadcast::error::RecvError::Closed)=>break,
                };
                let Ok(grant)=Self::current_task_projection(&task_service,peer,&task_id,&session).await else{break};
                *current_grant.write().unwrap_or_else(|error|error.into_inner())=grant;
                let payload=match (attachment.project)(event) {
                    Ok(Some(payload))=>payload,Ok(None)=>continue,
                    Err(error) if matches!(error.code,ErrorCode::Forbidden|ErrorCode::NotLinked|ErrorCode::NotFound)=>break,
                    Err(_)=>Self::history_reset(),
                };
                if rpc.push(stream.clone(),seq,payload).await.is_err(){break;}
            }host.session_detach(SessionDetachRequest{remote_chat_id:remote}).await.ok();});
            let mut slots=service.attachments.lock().await;
            if let Some(previous)=slots.insert((Fingerprint(peer).to_hex(),key),forward.abort_handle()){previous.abort();}
            Ok(response)
        })
    }
    fn subscribe_overview(&self,peer:[u8;32],rpc:Arc<RpcConnection>)->std::pin::Pin<Box<dyn Future<Output=Result<Value,LinkError>>+Send+'_>> {
        let weak=self.0.clone();Box::pin(async move{
            let service=ComputerPeerHost(weak).service()?;
            // Watched before the grant is read, so a change in between is not missed.
            let mut changes=service.grants_changed.subscribe();
            let mut grant=Self::grant(&service,peer)?;let mut host=local_host::LocalComputerHost::named(service.state.clone(),grant.clone(),service.owner_name());let attachment=host.subscribe_overview_stream().await?;
            let stream=format!("overview:{}:{}",computer_fingerprint(service.manager.as_ref()),Fingerprint(peer).to_hex());let guard=rpc.open_stream(stream.clone()).map_err(|_|LinkError::new(ErrorCode::Busy,"Too many overview streams"))?;
            let mut live=attachment.live;let mut closed=rpc.subscribe_closed();
            let watcher=Arc::downgrade(&service);
            let forward=tokio::spawn(async move{let _guard=guard;loop{tokio::select!{
                // First, so no row goes out under a grant its owner has already taken back.
                biased;
                _=closed.changed()=>break,
                changed=changes.changed()=>{
                    let Some(service)=watcher.upgrade()else{break};
                    if changed.is_err(){break;}
                    // Paused or unlinked: the connection is on its way out too.
                    let Ok(current)=Self::grant(&service,peer)else{break};
                    if current==grant {continue;}
                    grant=current;
                    host=local_host::LocalComputerHost::named(service.state.clone(),grant.clone(),service.owner_name());
                    let Ok(notice)=serde_json::to_value(OverviewNotice::GrantChanged{grant:grant.clone().into()})else{break};
                    if rpc.push(stream.clone(),0,notice).await.is_err(){break;}
                },
                event=live.recv()=>match event{Ok(frame)=>{let Some(event)=host.project_overview(frame.event())else{continue};let payload=match serde_json::to_value(event){Ok(payload)=>payload,Err(_)=>break};if rpc.push(stream.clone(),frame.id,payload).await.is_err(){break;}},
                    // Too many changes at once to send each: the other side lists again, and keeps this stream.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_))=>if rpc.push(stream.clone(),0,json!({"type":"snapshot"})).await.is_err(){break;},
                    Err(tokio::sync::broadcast::error::RecvError::Closed)=>break},
            }}});
            // A computer that subscribes again gets one stream, not each change twice.
            if let Some(previous)=service.attachments.lock().await.insert((Fingerprint(peer).to_hex(),"overview".into()),forward.abort_handle()){previous.abort();}
            serde_json::to_value(attachment.response).map_err(internal)
        })
    }
}

fn drop_grace(service:&Arc<Computers>){service.update_pairing_window();}

pub fn routes()->Router<AppState>{
    Router::new()
        .route("/api/computers",get(list))
        .route("/api/computers/presence",get(presence))
        .route("/api/computers/self",axum::routing::patch(patch_self))
        .route("/api/computers/pairing",post(mint_pairing).delete(close_pairing))
        .route("/api/computers/link",post(link))
        .route("/api/computers/requests/{id}/approve",post(approve))
        .route("/api/computers/requests/{id}/decline",post(decline).delete(decline))
        .route("/api/computers/{id}",get(get_computer).patch(patch_computer).delete(revoke_computer))
        .route("/api/computers/{id}/revoke",post(revoke_computer).delete(revoke_computer))
        .route("/api/computers/{id}/delete",delete(delete_computer).post(delete_computer))
        .route("/api/computers/{id}/activity",get(activity))
        .route("/api/computers/{id}/workspaces/{workspace}/chats",post(remote_chats::start))
        .route("/api/chats/{id}/computers/{computer}/continue",post(continue_on::continue_chat))
        .route("/api/chats/{id}/bring-back",post(continue_on::bring_back))
        .route("/api/sessions/@{cid}/{sid}/open",post(remote_chats::open))
        .route("/api/computers/{id}/catalog",get(catalog))
        .merge(nearby::routes())
}
fn service(state:&AppState)->Result<Arc<Computers>,Response>{state.computers().cloned().ok_or_else(||error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None))}
fn settings(state:&AppState,req:&Request)->Result<(),Response>{require_grant(state,trusted_of(req).as_ref(),"settings.manage").map_or(Ok(()),Err)}
/// Trust and grant changes: full/local owner only, never a limited invitation.
fn owner(state:&AppState,req:&Request)->Result<(),Response>{require_owner(state,trusted_of(req).as_ref()).map_or(Ok(()),Err)}
pub(crate) fn remote_refusal(state:&AppState,req:&Request,id:&str)->Option<Response>{
    let computers=state.computers()?;if !computers.remotes.contains(id){return None};
    let path=req.uri().path();
    let suffix=path.strip_prefix(&format!("/api/chats/{id}/")).unwrap_or("");
    let read=req.method()==axum::http::Method::GET&&matches!(suffix,""|"events");
    let method=req.method();
    let write=match suffix {
        "messages"|"abort"|"rename"|"bring-back"=>method==axum::http::Method::POST,
        "queue"=>method==axum::http::Method::PUT,
        "config"=>method==axum::http::Method::PATCH,
        _=>method==axum::http::Method::POST&&suffix.strip_prefix("requests/").is_some_and(|tail|!tail.is_empty()&&!tail.contains('/')),
    };
    // Only these methods cross to an explicitly implemented proxy handler. A linked id must
    // never inherit a native page, second-opinion, project, or generic unported-route answer.
    if read||write {return None;}
    Some(error_response(StatusCode::FORBIDDEN,"remote_chat_paths","This route is not available for a linked chat; use the linked computer's session API",None))
}

async fn list(State(state):State<AppState>,req:Request)->Response{if let Err(error)=settings(&state,&req){return error}let Ok(service)=service(&state)else{return error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None)};Json(ComputersResponse{this_computer:service.self_view(),computers:service.views(),pairing:service.pairing(),pending:service.nearby_views(),approvals:service.pending_approvals()}).into_response()}
async fn catalog(State(state):State<AppState>,HttpPath(id):HttpPath<String>,req:Request)->Response{
    if let Err(error)=settings(&state,&req){return error}
    let Ok(service)=service(&state)else{return error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None)};
    let record=match service.record_remote(&id){Ok(record)=>record,Err(error)=>return error.into_response()};
    match service.call::<_,CatalogGetResponse>(&record.fingerprint,LinkMethod::CatalogGet,&EmptyRequest{}).await {Ok(value)=>Json(value).into_response(),Err(error)=>error.into_response()}
}
async fn presence(State(state):State<AppState>,req:Request)->Response{if let Err(error)=settings(&state,&req){return error}match service(&state){Ok(service)=>Json(service.records().iter().filter_map(|record|service.computer_info(&record.fingerprint)).collect::<Vec<_>>()).into_response(),Err(error)=>error}}
async fn get_computer(State(state):State<AppState>,HttpPath(id):HttpPath<String>,req:Request)->Response{if let Err(error)=settings(&state,&req){return error}let service=match service(&state){Ok(service)=>service,Err(error)=>return error};let record=match service.record_by_id(&id){Ok(record)=>record,Err(error)=>return error.into_response()};match service.view(&record){Ok(view)=>Json(view).into_response(),Err(error)=>error.into_response()}}
async fn patch_self(State(state):State<AppState>,req:Request)->Response{if let Err(error)=owner(&state,&req){return error}let Ok(service)=service(&state)else{return error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None)};let body=match object_body(req,MAX_REQUEST_BYTES).await{Ok(body)=>body,Err(error)=>return error};let patch:SelfPatch=match serde_json::from_value(body){Ok(patch)=>patch,Err(_)=>return invalid("name and reachable_on have their expected types")};if patch.name.as_ref().is_some_and(|name|validate_name(name).is_err()){return invalid("name must be 1-128 printable characters")};if patch.reachable_on.as_ref().is_some_and(|value|Some(value)!=service.settings.reachable_on.as_ref()){return ComputerError::new(StatusCode::CONFLICT,"restart_required","Changing reachable_on requires a restart").into_response()}
        if let Some(name)=patch.name.clone() {
            let file=service.state.config().config_dir.as_deref().map(|dir|dir.join(awui_core::user_config::CONFIG_FILE));
            if let Some(file)=file
                && let Err(error)=awui_core::settings_edit::write_patch(&file,serde_json::json!({"linkName":name}).as_object().unwrap())
            { return ComputerError::new(StatusCode::BAD_REQUEST,"invalid_name",error.message).into_response(); }
            *service.owner_name.lock().expect("owner name lock poisoned")=name;
        }
        Json(service.self_view()).into_response()}
async fn mint_pairing(State(state):State<AppState>,req:Request)->Response{if let Err(error)=owner(&state,&req){return error}let Ok(service)=service(&state)else{return error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None)};let body=match object_body(req,MAX_REQUEST_BYTES).await{Ok(body)=>body,Err(error)=>return error};let request:PairingRequest=match serde_json::from_value(body){Ok(request)=>request,Err(_)=>return invalid("level and folders are required")};let grant=match make_grant(request.level,request.folders,&state){Ok(grant)=>grant,Err(error)=>return error.into_response()};match service.open_pairing(grant,request.ttl).await{Ok(pairing)=>Json(pairing).into_response(),Err(error)=>error.into_response()}}
async fn close_pairing(State(state):State<AppState>,req:Request)->Response{if let Err(error)=owner(&state,&req){return error}match service(&state){Ok(service)=>{service.pairing_lock().take();service.update_pairing_window();service.retire_listener_if_unused().await;Json(json!({"closed":true})).into_response()},Err(error)=>error}}
async fn link(State(state):State<AppState>,req:Request)->Response{if let Err(error)=owner(&state,&req){return error}let Ok(service)=service(&state)else{return error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None)};let body=match object_body(req,MAX_REQUEST_BYTES).await{Ok(body)=>body,Err(error)=>return error};let request:LinkRequest=match serde_json::from_value(body){Ok(request)=>request,Err(_)=>return invalid("code must be a linking code")};if request.code.len()>awui_link::pairing::MAX_CODE_BYTES{return invalid("code is too long")}match service.link_by_code(&request.code).await{Ok(record)=>Json(record).into_response(),Err(error)=>error.into_response()}}
async fn patch_computer(State(state):State<AppState>,HttpPath(id):HttpPath<String>,req:Request)->Response{if let Err(error)=owner(&state,&req){return error}let Ok(service)=service(&state)else{return error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None)};let body=match object_body(req,MAX_REQUEST_BYTES).await{Ok(body)=>body,Err(error)=>return error};let patch:ComputerPatch=match serde_json::from_value(body){Ok(patch)=>patch,Err(_)=>return invalid("The computer patch is invalid")};match service.patch(&id,patch){Ok(record)=>Json(record).into_response(),Err(error)=>error.into_response()}}
async fn revoke_computer(State(state):State<AppState>,HttpPath(id):HttpPath<String>,req:Request)->Response{if let Err(error)=owner(&state,&req){return error}match service(&state){Ok(service)=>match service.unlink(&id).await{Ok(())=>Json(json!({"deleted":true})).into_response(),Err(error)=>error.into_response()},Err(error)=>error}}
async fn delete_computer(State(state):State<AppState>,HttpPath(id):HttpPath<String>,req:Request)->Response{revoke_computer(State(state),HttpPath(id),req).await}
async fn approve(State(state):State<AppState>,HttpPath(id):HttpPath<String>,req:Request)->Response{if let Err(error)=owner(&state,&req){return error}let Ok(service)=service(&state)else{return error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None)};if id.starts_with("ask-"){if !service.asks.decide(&id,true){return ComputerError::new(StatusCode::NOT_FOUND,"unknown_approval","No pending approval with that id").into_response()};return Json(json!({"decided":true})).into_response()};let Ok(id)=id.parse::<u64>()else{return not_found().into_response()};match service.decide(id,true).await{Ok(Some(record))=>Json(record).into_response(),Ok(None)=>not_found().into_response(),Err(error)=>error.into_response()}}
async fn decline(State(state):State<AppState>,HttpPath(id):HttpPath<String>,req:Request)->Response{if let Err(error)=owner(&state,&req){return error}let Ok(service)=service(&state)else{return error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None)};if id.starts_with("ask-"){if !service.asks.decide(&id,false){return ComputerError::new(StatusCode::NOT_FOUND,"unknown_approval","No pending approval with that id").into_response()};return Json(json!({"decided":true})).into_response()};let Ok(id)=id.parse::<u64>()else{return not_found().into_response()};match service.decide(id,false).await{Ok(Some(_))=>not_found().into_response(),Ok(None)=>Json(json!({"declined":true})).into_response(),Err(error)=>error.into_response()}}
async fn activity(State(state):State<AppState>,HttpPath(id):HttpPath<String>,req:Request)->Response{if let Err(error)=settings(&state,&req){return error}let Ok(service)=service(&state)else{return error_response(StatusCode::NOT_FOUND,"computers_off","Linked computers are not enabled",None)};let record=match service.record_by_id(&id){Ok(record)=>record,Err(error)=>return error.into_response()};let text=tokio::fs::read_to_string(service.state.config().state_dir.join("link").join("audit.jsonl")).await.unwrap_or_default();let events=text.lines().rev().filter_map(|line|serde_json::from_str::<Value>(line).ok()).filter(|event|event.get("computer").and_then(Value::as_str).is_none_or(|fp|fp==record.fingerprint)).take(100).collect::<Vec<_>>();Json(json!({"tasks":[],"events":events})).into_response()}

fn internal(error:serde_json::Error)->LinkError{LinkError::new(ErrorCode::InternalError,format!("Could not encode response: {error}"))}
fn now_ms()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0,|duration|duration.as_millis() as i64)}
fn computer_name() -> String { awui_core::platform::computer_name().unwrap_or_else(|| "This computer".into()) }
fn computer_fingerprint(manager:&LinkManager)->String{Fingerprint(manager.fingerprint()).to_hex()}
pub(crate) fn short_id(id:&str)->String{id.chars().take(8).collect()}
pub(crate) fn public_id(record:&ComputerRecord)->String{short_id(&record.fingerprint)}
fn store_records(service:&Arc<Computers>)->Vec<ComputerRecord>{service.store.lock().expect("computer store lock poisoned").records().to_vec()}
fn record_addresses(record:&ComputerRecord)->Vec<String>{record.addresses.clone()}

#[derive(Debug)]
pub struct ComputerError{status:StatusCode,code:String,message:String}
impl ComputerError{pub fn new(status:StatusCode,code:impl Into<String>,message:impl Into<String>)->Self{Self{status,code:code.into(),message:message.into()}}pub fn code(&self)->&str{&self.code}pub fn message(&self)->&str{&self.message}}
impl IntoResponse for ComputerError{fn into_response(self)->Response{crate::app::domain_error_response(self.status,self.code,&self.message)}}
fn not_found()->ComputerError{ComputerError::new(StatusCode::NOT_FOUND,"computer_not_found","No such linked computer")}
fn invalid(message:&str)->Response{ComputerError::new(StatusCode::BAD_REQUEST,"invalid_request",message).into_response()}
fn store_error(error:awui_link::store::StoreError)->ComputerError{match error{awui_link::store::StoreError::UnknownComputer(_)=>not_found(),awui_link::store::StoreError::DuplicateId(_)|awui_link::store::StoreError::DuplicateFingerprint|awui_link::store::StoreError::AtCapacity=>ComputerError::new(StatusCode::CONFLICT,"already_linked",error.to_string()),_=>ComputerError::new(StatusCode::BAD_REQUEST,"invalid_computer",error.to_string())}}
async fn timeout_call<F:Future<Output=Result<R,awui_link::rpc::RpcError>>,R>(call:F)->Result<R,ComputerError>{match tokio::time::timeout(Duration::from_secs(20),call).await{Ok(Ok(result))=>Ok(result),Ok(Err(awui_link::rpc::RpcError::Closed))=>Err(ComputerError::new(StatusCode::SERVICE_UNAVAILABLE,"computer_offline","The linked computer went offline before it answered")),Ok(Err(error))=>Err(ComputerError::new(StatusCode::BAD_GATEWAY,"link_call_failed",match &error{awui_link::rpc::RpcError::Link(link)=>format!("{}: {}",link.code.as_str(),link.message),_=>error.to_string()})),Err(_)=>Err(ComputerError::new(StatusCode::GATEWAY_TIMEOUT,"link_call_timeout","The linked computer did not answer in time"))}}

#[cfg(test)]
#[tokio::test(start_paused = true)]
async fn target_terminal_wait_finishes_before_the_caller_deadline() {
    let result = timeout_call(async {
        tokio::time::timeout(crate::computers::local_terms::TERMINAL_WAIT, std::future::pending::<Result<EmptyResponse, awui_link::rpc::RpcError>>()).await.unwrap_or(Ok(EmptyResponse {}))
    }).await;
    assert!(result.is_ok());
}

#[derive(Debug,Clone,Copy,PartialEq,Eq,Serialize,serde::Deserialize)]
#[serde(rename_all="snake_case")]
pub enum ComputerState{Online,Offline,Paused,IdentityChanged}
#[derive(Debug,Clone,PartialEq,Eq,Serialize,serde::Deserialize)]
#[serde(rename_all="camelCase")]
pub struct ComputerInfo{pub id:String,pub name:String,pub state:ComputerState}

#[derive(Debug,Clone,Default,PartialEq,Serialize,serde::Deserialize)]
#[serde(rename_all="camelCase",default,deny_unknown_fields)]
pub struct GrantDto{pub level:Level,pub folders:Vec<String>,pub harnesses:Vec<String>,pub ceiling:Option<PermissionCeiling>,pub max_tasks:Option<usize>,pub ask_first:bool}
impl From<Grant> for GrantDto{fn from(grant:Grant)->Self{Self{level:grant.level,folders:grant.folders.into_iter().map(|folder|folder.to_string_lossy().into_owned()).collect(),harnesses:grant.harnesses,ceiling:grant.ceiling,max_tasks:grant.max_tasks,ask_first:grant.ask_first}}}
#[derive(Debug,Clone,Default,serde::Deserialize)]
#[serde(rename_all="camelCase",default,deny_unknown_fields)]
struct GrantPatch{level:Option<Level>,folders:Option<Vec<String>>,harnesses:Option<Vec<String>>,ceiling:Option<PermissionCeiling>,max_tasks:Option<Option<usize>>,ask_first:Option<bool>}
fn updated_grant(mut grant:Grant,patch:GrantPatch,state:&AppState)->Result<Grant,ComputerError>{
    if let Some(level)=patch.level {
        let defaults=Grant::new(level);
        grant.level=level;
        grant.ceiling=Some(match level{Level::RunAgents|Level::FullControl=>PermissionCeiling::AutoEdit,_=>PermissionCeiling::ReadOnly});
        grant.max_tasks=defaults.max_tasks;
        grant.ask_first=defaults.ask_first;
    }
    if let Some(folders)=patch.folders { grant.folders=validate_folders(folders,state)?; }
    if let Some(harnesses)=patch.harnesses {
        if harnesses.len()>MAX_HARNESSES||harnesses.iter().any(|id|id.is_empty()||id.len()>128){return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_grant","Harness ids are invalid"));}
        grant.harnesses=harnesses;
    }
    if let Some(ceiling)=patch.ceiling {
        if ceiling==PermissionCeiling::FullAccess{return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_grant","A linked computer cannot have full-access permission"));}
        grant.ceiling=Some(ceiling);
    }
    if let Some(tasks)=patch.max_tasks {
        if tasks.is_some_and(|tasks|tasks==0||tasks>64){return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_grant","maxTasks must be 1-64 or null"));}
        grant.max_tasks=tasks;
    }
    if let Some(ask)=patch.ask_first { grant.ask_first=ask; }
    Ok(grant)
}
fn validate_folders(folders:Vec<String>,state:&AppState)->Result<Vec<PathBuf>,ComputerError>{if folders.len()>MAX_FOLDERS{return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_grant","At most 64 folders may be granted"));}folders.into_iter().map(|folder|{let path=PathBuf::from(folder);let resolved=awui_core::platform::real_path(&path).map_err(|_|ComputerError::new(StatusCode::BAD_REQUEST,"invalid_grant","A granted folder does not exist"))?;if !state.config().workspace_roots.iter().filter_map(|root|awui_core::platform::real_path(root).ok()).any(|root|resolved.starts_with(root)){return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_grant","Granted folders must be inside this computer's workspace roots"));}Ok(resolved)}).collect()}
fn make_grant(level:Level,folders:Vec<String>,state:&AppState)->Result<Grant,ComputerError>{let mut grant=Grant::new(level);grant.folders=if folders.is_empty(){state.config().workspace_roots.iter().filter_map(|root|awui_core::platform::real_path(root).ok()).collect()}else{validate_folders(folders,state)?};Ok(grant)}
fn validate_name(name:&str)->Result<(),ComputerError>{if name.trim().is_empty()||name.chars().count()>128||name.chars().any(char::is_control){return Err(ComputerError::new(StatusCode::BAD_REQUEST,"invalid_name","A computer name must be 1-128 printable characters"));}Ok(())}

#[derive(Debug,Clone,Serialize,serde::Deserialize)]
#[serde(rename_all="camelCase")]
struct SelfComputer{name:String,enabled:bool,reachable_on:Option<String>,port:u16,fingerprint:String,address:Option<String>}
#[derive(Debug,Clone,Serialize)]
#[serde(rename_all="camelCase")]
struct PairingView{expires_at:i64}
#[derive(Debug,Serialize)]
#[serde(rename_all="camelCase")]
struct ComputersResponse{#[serde(rename="self")]this_computer:SelfComputer,computers:Vec<Computer>,pairing:Option<PairingView>,pending:Vec<awui_api::NearbyRequest>,approvals:Vec<awui_api::PendingApproval>}
#[derive(Debug,Clone,PartialEq,Serialize,serde::Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Computer{id:String,name:String,nickname:Option<String>,state:ComputerState,grant:GrantDto,#[serde(default)]outbound_grant:GrantDto,#[serde(default)]outbound_offer:Option<Level>,#[serde(default)]outbound_limit:Option<Level>,paused:bool,created_at:i64,last_seen:Option<i64>,addresses:Vec<String>,extra:std::collections::BTreeMap<String,Value>}
#[derive(Debug,serde::Deserialize)]#[serde(rename_all="camelCase",deny_unknown_fields)]struct SelfPatch{name:Option<String>,reachable_on:Option<String>}
#[derive(Debug,serde::Deserialize)]#[serde(rename_all="camelCase",deny_unknown_fields)]struct PairingRequest{level:Level,#[serde(default)]folders:Vec<String>,#[serde(default)]ttl:Option<u64>}
#[derive(Debug,Serialize)]#[serde(rename_all="camelCase")]struct PairingResponse{code:String,expires_at:i64,#[serde(skip_serializing_if="Option::is_none")]qr_png:Option<String>}
#[derive(Debug,serde::Deserialize)]#[serde(rename_all="camelCase",deny_unknown_fields)]struct LinkRequest{code:String}
#[derive(Debug,Default,serde::Deserialize)]#[serde(rename_all="camelCase",default,deny_unknown_fields)]struct ComputerPatch{nickname:Option<String>,name:Option<String>,grant:Option<GrantPatch>,#[serde(deserialize_with="given")]outbound_limit:Option<Option<Level>>,paused:Option<bool>}
/// A field that was sent, null included: null lifts a limit, and leaving the field out keeps it.
fn given<'de,D:serde::Deserializer<'de>,T:serde::Deserialize<'de>>(deserializer:D)->Result<Option<T>,D::Error>{T::deserialize(deserializer).map(Some)}
