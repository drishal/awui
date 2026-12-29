//! Board bots and rooms (`src/server/boards/`), the web-only surfaces: a bot is a
//! named harness profile, a room is a project's set of members.
pub mod memory;
mod budgets;
mod store;
pub(crate) mod manager;
mod sessions;
mod turn_runner;
use std::path::{Path,PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use self::budgets::Spend;

/// At most this many bots and rooms each.
const MAX_BOTS: usize = 64;
const MAX_ROOMS: usize = 64;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn random_id(bytes: usize) -> String {
    let mut out = String::new();
    for _ in 0..bytes {
        let byte: u8 = rand::random();
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// What makes a bot an agent every surface shares (Team, rooms, delegation, starting a chat): the fields a
/// delegation role had (protocol.ts's `agentDelegationShape`). Absent is the old bot: write access, no worktree,
/// its own seat, no caps.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDelegation {
    #[serde(default, skip_serializing_if = "Option::is_none")] pub route: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub access: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub isolation: Option<String>,
    /// Delegated, it runs on the delegating chat's harness and that harness's default model.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub follow_caller: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub fallback_harness: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub max_per_task: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub max_concurrent: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub max_per_session: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub max_depth: Option<u32>,
    /// The projects (workspace ids) where a delegating chat is offered it; absent is every project.
    #[serde(default, skip_serializing_if = "Option::is_none")] pub projects: Option<Vec<String>>,
}

impl AgentDelegation {
    /// Apply the delegation keys a create or patch body named, checked as the TS schema checks them; null clears one.
    pub fn apply(&mut self, patch: &serde_json::Map<String, Value>) -> Result<(), BoardError> {
        fn text(patch: &serde_json::Map<String, Value>, key: &str, max: usize, allowed: Option<&[&str]>) -> Result<Option<Option<String>>, BoardError> {
            let Some(value) = patch.get(key) else { return Ok(None) };
            if value.is_null() { return Ok(Some(None)); }
            let Some(text) = value.as_str().map(str::trim) else { return Err(invalid(&format!("{key}: must be a string"))) };
            if text.chars().count() > max || allowed.is_some_and(|allowed| !allowed.contains(&text)) { return Err(invalid(&format!("{key}: not an accepted value"))); }
            Ok(Some(Some(text.to_string())))
        }
        fn number(patch: &serde_json::Map<String, Value>, key: &str, min: u64, max: u64) -> Result<Option<Option<u32>>, BoardError> {
            let Some(value) = patch.get(key) else { return Ok(None) };
            if value.is_null() { return Ok(Some(None)); }
            match value.as_u64() { Some(n) if (min..=max).contains(&n) => Ok(Some(Some(n as u32))), _ => Err(invalid(&format!("{key}: must be a whole number from {min} to {max}"))) }
        }
        if let Some(route) = text(patch, "route", 2_000, None)? { self.route = route.filter(|route| !route.is_empty()); }
        if let Some(access) = text(patch, "access", 16, Some(&["read-only", "write"]))? { self.access = access; }
        if let Some(isolation) = text(patch, "isolation", 16, Some(&["none", "worktree"]))? { self.isolation = isolation; }
        if let Some(value) = patch.get("followCaller") { self.follow_caller = match value { Value::Null => None, Value::Bool(on) => Some(*on), _ => return Err(invalid("followCaller: must be true or false")) }; }
        if let Some(fallback) = text(patch, "fallbackHarness", 64, None)? {
            if fallback.as_deref().is_some_and(|id| awui_orchestrate::HarnessId::parse(id).is_err()) { return Err(invalid("fallbackHarness: not a harness id")); }
            self.fallback_harness = fallback;
        }
        if let Some(n) = number(patch, "maxPerTask", 1, 64)? { self.max_per_task = n; }
        if let Some(n) = number(patch, "maxConcurrent", 1, 64)? { self.max_concurrent = n; }
        if let Some(n) = number(patch, "maxPerSession", 1, 500)? { self.max_per_session = n; }
        if let Some(n) = number(patch, "maxDepth", 0, 4)? { self.max_depth = n; }
        if let Some(value) = patch.get("projects") {
            let ids = match value { Value::Null => Vec::new(), Value::Array(ids) => ids.iter().map(|id| id.as_str().filter(|id| (1..=64).contains(&id.len())).map(str::to_string)).collect::<Option<Vec<_>>>().ok_or_else(|| invalid("projects: must be project ids"))?, _ => return Err(invalid("projects: must be a list of project ids")) };
            if ids.len() > 32 { return Err(invalid("projects: at most 32")); }
            self.projects = (!ids.is_empty()).then_some(ids);
        }
        Ok(())
    }
}

/// One agent: a Team bot, a room seat, a delegation role and a start-a-chat preset are all this record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotRecord {
    pub id: String,
    pub name: String,
    #[serde(rename = "harnessId")]
    pub harness_id: String,
    pub model: Option<String>,
    #[serde(rename = "thinkingLevel")]
    pub thinking_level: Option<String>,
    pub instructions: String,
    pub role: String,
    pub accent: Option<String>,
    #[serde(rename = "permissionMode")]
    pub permission_mode: Option<String>,
    /// Retired: never read, since every Awui thread may delegate. Kept so older stores and clients still parse.
    #[serde(default)]
    pub dispatcher: bool,
    #[serde(rename = "preferredBotIds", default)]
    pub preferred_bot_ids: Vec<String>,
    #[serde(rename = "maxCost", default)]
    pub max_cost: Option<f64>,
    #[serde(rename = "maxInvocations", default)]
    pub max_invocations: Option<u32>,
    #[serde(rename = "memoryEnabled", default = "default_true")]
    pub memory_enabled: bool,
    #[serde(rename = "autoAcceptWorklog", default)]
    pub auto_accept_worklog: bool,
    #[serde(default = "default_tone")]
    pub tone: String,
    #[serde(flatten)]
    pub agent: AgentDelegation,
    #[serde(default = "default_revision")]
    pub revision: u32,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: i64,
}

fn default_true() -> bool { true }
fn default_tone() -> String { "plain".to_string() }
fn default_revision() -> u32 { 1 }

/// One bot's seat in a room.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberRecord {
    #[serde(default)]
    pub id: String,
    #[serde(rename = "botId")]
    pub bot_id: String,
    pub handle: String,
    pub rank: i64,
    #[serde(rename = "canLead")]
    pub can_lead: bool,
    pub consultable: bool,
    #[serde(default)]
    pub consultants: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(rename = "nativeSession", default)]
    pub native_session: Option<NativeSessionRef>,
    #[serde(rename = "deliveredSeq", default)]
    pub delivered_seq: i64,
    #[serde(rename = "sessionRevision", default)]
    pub session_revision: u32,
}

/// A room membership's native identity is persisted for resume, never sent to the browser.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct NativeSessionRef {
    #[serde(rename = "harnessId")]
    pub harness_id: String,
    #[serde(rename = "nativeId")]
    pub native_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomRecord {
    pub id: String,
    pub name: String,
    pub topic: Option<String>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: String,
    #[serde(rename = "workspaceName", default)]
    pub workspace_name: String,
    #[serde(rename = "workspacePath", default)]
    pub workspace_path: String,
    #[serde(default)]
    pub archived: bool,
    #[serde(rename = "leadMemberId", default)]
    pub lead_member_id: Option<String>,
    #[serde(default)]
    pub members: Vec<MemberRecord>,
    #[serde(default)]
    pub budgets: RoomBudgets,
    #[serde(default)]
    pub tombstones: Vec<NativeSessionRef>,
    #[serde(rename = "createdAt")]
    pub created_at: i64,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomBudgets {
    #[serde(rename = "maxDirectResponders", default="default_responders")] pub max_direct_responders: usize,
    #[serde(rename = "maxConsultRequests", default="default_consults")] pub max_consult_requests: usize,
    #[serde(rename = "maxInvocations", default="default_invocations")] pub max_invocations: usize,
    #[serde(rename = "maxInvocationsPerMember", default="default_member_invocations")] pub max_invocations_per_member: usize,
    #[serde(rename = "turnWallClockMs", default="default_wall_clock")] pub turn_wall_clock_ms: u64,
    #[serde(rename = "queueMax", default="default_queue_max")] pub queue_max: usize,
    #[serde(rename = "maxCost", default)] pub max_cost: Option<f64>,
}
impl Default for RoomBudgets {fn default()->Self{Self{max_direct_responders:4,max_consult_requests:4,max_invocations:8,max_invocations_per_member:3,turn_wall_clock_ms:180_000,queue_max:20,max_cost:None}}}
fn default_responders()->usize{4} fn default_consults()->usize{4} fn default_invocations()->usize{8} fn default_member_invocations()->usize{3} fn default_wall_clock()->u64{180_000} fn default_queue_max()->usize{20}

/// A refusal with the status and code its route sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

fn invalid(message: &str) -> BoardError {
    BoardError {
        status: 400,
        code: "invalid_request",
        message: message.to_string(),
    }
}

/// One room's live turn state: its record log, the active turn, the queue, the requests a
/// bot raised, and the one chat running now (what Stop aborts).
#[derive(Default)]
pub struct RoomRuntime {
    pub records: Vec<Value>,
    /// Projected in-memory openings; only settled records append to the durable log.
    pub live_runs:Vec<Value>,
    pub active: Option<Value>,
    pub queued: Vec<Value>,
    pub pending: Vec<Value>,
    pub next_seq: i64,
    pub last_event: u64,
    pub stop: Option<Arc<AtomicBool>>,
    pub active_chat: Option<Arc<awui_harness::chats::Chat>>,
    pub active_turn_id: Option<String>,
    pub client_turns: std::collections::BTreeMap<String,Value>,
    pub frames:std::collections::VecDeque<(u64,Value)>,
    pub generation:u64,
}

impl std::fmt::Debug for RoomRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomRuntime")
            .field("records", &self.records.len())
            .field("active", &self.active)
            .field("queued", &self.queued)
            .field("pending", &self.pending)
            .finish()
    }
}

/// The profiles and rooms this server keeps.
pub struct Board {
    bots: Mutex<Vec<BotRecord>>,
    rooms: Mutex<Vec<RoomRecord>>,
    /// The chat registry that owns each membership's native session.
    chats: std::sync::OnceLock<Arc<awui_harness::chats::Chats>>,
    /// Each room's live turn state, kept in memory: the turn engine restarts with the process.
    runtime: Mutex<std::collections::HashMap<String, RoomRuntime>>,
    /// Serializes sequence assignment and durable fsync, not event subscriptions.
    append_lock: Mutex<()>,
    /// Each room's viewers, one broadcast per room: a frame is a RoomEvent.
    events: Mutex<std::collections::HashMap<String, tokio::sync::broadcast::Sender<Value>>>,
    sessions: std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String,Arc<awui_harness::chats::Chat>>>>,
    store: Option<store::BoardStore>,
    load_problem: Option<BoardError>,
    memory: Arc<memory::MemoryStore>,
}

impl std::fmt::Debug for Board {
    fn fmt(&self, f:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        f.debug_struct("Board")
            .field("bots",&self.bots.lock().map(|bots|bots.len()).unwrap_or(0))
            .field("rooms",&self.rooms.lock().map(|rooms|rooms.len()).unwrap_or(0))
            .field("sessions",&self.sessions.lock().map(|sessions|sessions.len()).unwrap_or(0))
            .finish()
    }
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct Stored {
    #[serde(default)]
    bots: Vec<BotRecord>,
    #[serde(default)]
    rooms: Vec<RoomRecord>,
}

impl Board {
    /// Access the bot's same memory store. One instance is never two writers.
    pub fn memory(&self) -> &Arc<memory::MemoryStore> { &self.memory }
    fn require_healthy(&self) -> Result<(), BoardError> { if let Some(error)=&self.load_problem {Err(error.clone())}else{Ok(())} }
    fn save_bots(&self) -> Result<(), BoardError> {self.require_healthy()?; if let Some(store)=&self.store {store.save_bots(&self.bots())?;} Ok(())}
    fn save_rooms(&self, room:&RoomRecord) -> Result<(),BoardError> {self.require_healthy()?; if let Some(store)=&self.store {store.save_room_config(room)?;store.save_rooms_index(&self.rooms())?;} Ok(())}
    fn save_runtime(&self, id:&str) -> Result<(),BoardError>{
        let Some(store)=&self.store else{return Ok(());};
        let (_,active,queued,_,_)=self.runtime_of(id);
        let runtime=self.runtime.lock().map_err(|_|BoardError{status:500,code:"internal",message:"The room runtime is unavailable".into()})?;
        let state=runtime.get(id);
        let previous=store.read_runtime(id)?.unwrap_or_else(||json!({}));
        let client_turns=state.map(|state|state.client_turns.iter().map(|(id,turn)|json!({"clientId":id,"turn":turn})).collect::<Vec<_>>()).unwrap_or_else(||previous["clientTurns"].as_array().cloned().unwrap_or_default());
        store.save_runtime(id,&json!({"activeTurnId":active.as_ref().and_then(|turn|turn["id"].as_str()),"queue":queued,"generation":state.map_or_else(||previous["generation"].as_u64().unwrap_or(0),|state|state.generation),"clientTurns":client_turns}))
    }
    fn restore_interrupted(&self) {
        if self.store.is_none(){return;}
        let now=now_ms();
        for room in self.rooms() {
            let runtime=self.store.as_ref().and_then(|store|store.read_runtime(&room.id).ok()).flatten().unwrap_or(json!({"activeTurnId":null,"queue":[],"generation":0}));
            let active_id=runtime.get("activeTurnId").and_then(Value::as_str);
            let queued=runtime.get("queue").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut notices=Vec::new();
            if let Some(turn_id)=active_id { notices.push(json!({"kind":"notice","id":uuid(),"turnId":turn_id,"level":"warning","text":"A running turn was interrupted by a server restart; nothing was resumed."})); }
            notices.extend(queued.iter().map(|turn|json!({"kind":"notice","id":uuid(),"turnId":turn["id"].as_str().unwrap_or(""),"level":"warning","text":format!("A queued turn was interrupted by a server restart and was not resumed: {}",turn["text"].as_str().unwrap_or("").chars().take(120).collect::<String>())})));
            let prior=self.runtime_of(&room.id).0;
            notices.retain(|notice|!prior.iter().any(|record|record["kind"]=="notice"&&record["turnId"]==notice["turnId"]&&record["text"]==notice["text"]));
            if !notices.is_empty() { let _=self.try_append_records(&room.id,notices); }
            // A retry of either a running or queued turn must resolve as interrupted, never queued again.
            // TS repairs these keys before draining the saved queue (`manager.start`).
            for entry in runtime.get("clientTurns").and_then(Value::as_array).into_iter().flatten() {
                let Some((client, mut turn))=entry.get("clientId").and_then(Value::as_str).map(str::to_string).zip(entry.get("turn").cloned()) else { continue };
                if matches!(turn["state"].as_str(),Some("queued"|"running"|"waiting_for_user"|"stopping")) { turn["state"]=json!("interrupted");turn["endedAt"]=json!(now); }
                let _=self.runtime.lock().map(|mut runtime|runtime.entry(room.id.clone()).or_default().client_turns.insert(client,turn));
            }
            self.runtime.lock().unwrap().entry(room.id.clone()).or_default().generation=runtime.get("generation").and_then(Value::as_u64).unwrap_or(0).saturating_add(1);
            let _=self.save_runtime(&room.id);
        }
    }

    pub fn open(file: Option<PathBuf>) -> Self {
        if file.is_none() {
            return Self { chats:std::sync::OnceLock::new(),bots:Mutex::new(Vec::new()),rooms:Mutex::new(Vec::new()),runtime:Mutex::new(std::collections::HashMap::new()),append_lock:Mutex::new(()),sessions:std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),events:Mutex::new(std::collections::HashMap::new()),store:None,load_problem:None,memory:Arc::new(memory::MemoryStore::memory()) };
        }
        // The legacy flat file was this port's own pre-durable format. It is imported explicitly,
        // not presented as a TS version-1 store. The durable <file parent>/boards tree wins.
        let mut legacy = Stored::default();
        if let Some(path) = &file
            && let Ok(text) = std::fs::read_to_string(path)
            && let Ok(parsed) = serde_json::from_str::<Stored>(&text)
        {
            legacy = parsed;
        }
        let root=file.as_ref().and_then(|path| path.parent()).unwrap_or_else(||Path::new(""));
        let durable=file.as_ref().map(|_|store::BoardStore::new(root.join("boards")));
        let (contents,problem)=match durable.as_ref().map(|store|store.load()){None=>(store::Contents::default(),None),Some(Ok(contents))=>(contents,None),Some(Err(error))=>(store::Contents::default(),Some(error))};
        if problem.is_some() {
            let memory=Arc::new(memory::MemoryStore::open(file.as_ref().and_then(|path|path.parent()).map(|path|path.join("bot-memory"))));
            return Self {chats:std::sync::OnceLock::new(),bots:Mutex::new(Vec::new()),rooms:Mutex::new(Vec::new()),runtime:Mutex::new(std::collections::HashMap::new()),append_lock:Mutex::new(()),sessions:std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),events:Mutex::new(std::collections::HashMap::new()),store:durable,load_problem:problem,memory};
        }
        let legacy=migrate_legacy(legacy);
        let bots=if contents.bots.is_empty(){legacy.bots}else{contents.bots};
        let rooms=if contents.rooms.is_empty(){legacy.rooms}else{contents.rooms};
        let mut runtime_records=std::collections::HashMap::new();
        for room in &rooms {
            let records=match durable.as_ref() {
                Some(store)=>match store.read_records(&room.id,None,100_000) {
                    Ok(records)=>records,
                    Err(error)=>{
                        let memory=Arc::new(memory::MemoryStore::open(file.as_ref().and_then(|path|path.parent()).map(|path|path.join("bot-memory"))));
                        return Self{chats:std::sync::OnceLock::new(),bots:Mutex::new(Vec::new()),rooms:Mutex::new(Vec::new()),runtime:Mutex::new(std::collections::HashMap::new()),append_lock:Mutex::new(()),sessions:std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),events:Mutex::new(std::collections::HashMap::new()),store:durable,load_problem:Some(error),memory};
                    }
                },
                None=>Vec::new(),
            };
            let next_seq=records.last().and_then(|row|row["seq"].as_i64()).unwrap_or(0);
            let runtime=durable.as_ref().and_then(|store|store.read_runtime(&room.id).ok().flatten()).unwrap_or_else(||json!({}));
            let client_turns=runtime["clientTurns"].as_array().cloned().unwrap_or_default().into_iter().filter_map(|entry|Some((entry["clientId"].as_str()?.to_string(),entry["turn"].clone()))).collect();
            runtime_records.insert(room.id.clone(),RoomRuntime{records,next_seq,client_turns,generation:runtime["generation"].as_u64().unwrap_or(0),..Default::default()});
        }
        let board=Self {
            chats:std::sync::OnceLock::new(),
            bots: Mutex::new(bots),rooms:Mutex::new(rooms),runtime:Mutex::new(runtime_records),append_lock:Mutex::new(()),events:Mutex::new(std::collections::HashMap::new()),
            sessions:std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            memory:Arc::new(memory::MemoryStore::open(file.as_ref().and_then(|path|path.parent()).map(|path|path.join("bot-memory")))),
            store:durable,load_problem:None,
        };
        board.restore_interrupted();
        board
    }

    pub fn subscribe_room(&self, room_id: &str) -> tokio::sync::broadcast::Receiver<Value> {
        let mut events = self.events.lock().expect("the room event map");
        events
            .entry(room_id.to_string())
            .or_insert_with(|| tokio::sync::broadcast::channel(512).0)
            .subscribe()
    }

    pub fn room_replay(&self,room_id:&str,last:Option<u64>)->(Vec<Value>,u64,bool){
        let Ok(runtime)=self.runtime.lock()else{return(Vec::new(),0,true)};
        let (frames,head)=runtime.get(room_id).map_or((Vec::new(),0),|state|(state.frames.iter().map(|(_,event)|event.clone()).collect::<Vec<_>>(),state.last_event));
        let Some(last)=last else{return(Vec::new(),head,false)};
        let Some(first)=frames.first().and_then(|event|event["lastEventId"].as_u64())else{return(Vec::new(),head,last==head&&last==0)};
        let replayable=last>=first.saturating_sub(1)&&last<=head;
        (if replayable{frames.into_iter().filter(|event|event["lastEventId"].as_u64().is_some_and(|id|id>last)).collect()}else{Vec::new()},head,replayable)
    }

    /// One frame to every viewer of a room; the log id rides the frame as `lastEventId`.
    pub fn emit_room(&self, room_id: &str, mut event: Value) {
        let id = {
            let mut runtime = self.runtime.lock().expect("the room runtime map");
            let state = runtime.entry(room_id.to_string()).or_default();
            state.last_event += 1;
            if let Some(frame)=event.as_object_mut() {frame.insert("lastEventId".to_string(),json!(state.last_event));}
            state.frames.push_back((state.last_event,event.clone()));
            while state.frames.len()>512 {state.frames.pop_front();}
            state.last_event
        };
        if let Some(object) = event.as_object_mut() {
            object.insert("lastEventId".to_string(), json!(id));
        }
        let mut events = self.events.lock().expect("the room event map");
        let sender = events
            .entry(room_id.to_string())
            .or_insert_with(|| tokio::sync::broadcast::channel(512).0);
        let _ = sender.send(event);
    }

    /// Append records to a room's log: each takes its own seq, is emitted, and comes back.
    pub fn append_records(&self, room_id: &str, drafts: Vec<Value>) -> Vec<Value> {
        let at = now_ms();
        let mut out = Vec::new();
        let mut runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.entry(room_id.to_string()).or_default();
        for mut record in drafts {
            state.next_seq += 1;
            if let Some(object) = record.as_object_mut() {
                object.insert("seq".to_string(), json!(state.next_seq));
                object.entry("at").or_insert(json!(at));
            }
            state.records.push(record.clone());
            if state.records.len() > 2_000 {
                state.records.remove(0);
            }
            out.push(record);
        }
        drop(runtime);
        // Callers which acknowledge user work use `try_append_records`, which rolls back the
        // in-memory reservation when durable storage refuses the append.
        // The log is the room's live transcript: every viewer sees the record as it lands.
        for record in &out {
            self.emit_room(room_id, json!({ "type": "record", "record": record }));
        }
        out
    }

    /// Replace fields on one record already in the log (a consultation's outcome), and say so.
    pub fn pending_form(&self,room_id:&str,request_id:&str)->Option<String>{
        let (_,active,_,pending,_)=self.runtime_of(room_id);
        if !pending.iter().any(|row|row["id"].as_str()==Some(request_id)){return None;}
        let (invocation,native)=request_id.split_once(':')?;
        let (ok,chat)=(active.is_some(),self.runtime.lock().ok()?.get(room_id)?.active_chat.clone()?);
        if !ok{return None;}
        let _=invocation;chat.pending_form(native)
    }
    pub fn update_record(&self, room_id: &str, id: &str, patch: Value) -> Option<Value> {
        let updated = {
            let mut runtime = self.runtime.lock().ok()?;
            let state = runtime.get_mut(room_id)?;
            let record = state.records.iter_mut().find(|record| record.get("id").and_then(Value::as_str) == Some(id))?;
            if let (Some(record), Some(patch)) = (record.as_object_mut(), patch.as_object()) {
                for (key, value) in patch {
                    record.insert(key.clone(), value.clone());
                }
            }
            record.clone()
        };
        self.emit_room(room_id, json!({ "type": "record", "record": updated.clone() }));
        Some(updated)
    }
    /// Durable record acknowledgement. A rejected write leaves the in-memory reservation unchanged.
    pub fn try_append_records(&self, room_id:&str,drafts:Vec<Value>)->Result<Vec<Value>,BoardError>{
        self.require_healthy()?;
        if let Some(store)=&self.store {
            let _append=self.append_lock.lock().map_err(|_|BoardError{status:500,code:"internal",message:"The room append queue is unavailable".into()})?;
            let runtime=self.runtime.lock().map_err(|_|BoardError{status:500,code:"internal",message:"The room runtime is unavailable".into()})?;
            let mut seq=runtime.get(room_id).map_or(0,|state|state.next_seq);
            let mut assigned=Vec::with_capacity(drafts.len());
            for mut record in drafts {seq+=1;if let Some(map)=record.as_object_mut(){map.insert("seq".into(),json!(seq));map.entry("at").or_insert(json!(now_ms()));}assigned.push(record);}
            drop(runtime);
            store.append_records(room_id,&assigned)?;
            let mut runtime=self.runtime.lock().expect("the room runtime map");
            let mut out=Vec::new();let at=now_ms();
            {
                let state=runtime.entry(room_id.to_string()).or_default();
                let ids=assigned.iter().filter_map(|record|record["id"].as_str()).collect::<std::collections::BTreeSet<&str>>();
                state.live_runs.retain(|record|!ids.contains(record["id"].as_str().unwrap_or("")));
                for mut record in assigned {state.next_seq+=1;if let Some(map)=record.as_object_mut(){map.insert("seq".into(),json!(state.next_seq));map.entry("at").or_insert(json!(at));}state.records.push(record.clone());out.push(record.clone());}
            }
            drop(runtime);
            for record in &out {self.emit_room(room_id,json!({"type":"record","record":record}));}
            return Ok(out);
        }
        Ok(self.append_records(room_id,drafts))
    }
    /// Persist a run before exposing it as settled to a reader.
    pub fn append_durable_record(&self, room_id:&str,record:&Value)->bool {if let Some(store)=&self.store{store.append_records(room_id,std::slice::from_ref(record)).is_ok()}else{true}}
    fn bot_today(&self,bot_id:&str,since:i64)->Spend{
        let mut spend=Spend::default();
        for room in self.rooms() {
            let member_ids=room.members.iter().filter(|member|member.bot_id==bot_id).map(|member|member.id.as_str()).collect::<std::collections::BTreeSet<_>>();
            if member_ids.is_empty() {continue;}
            for record in self.runtime_of(&room.id).0 {
                if record["kind"]!="bot_run"||!member_ids.contains(record["memberId"].as_str().unwrap_or(""))||record["at"].as_i64().unwrap_or(0)<since{continue;}
                spend.add_run(&record["usage"]);
            }
        }
        spend
    }
    pub fn check_turn_budgets(&self,room_id:&str,direct:&[String])->Result<(),BoardError>{
        let Some(room)=self.room(room_id)else{return Err(BoardError{status:404,code:"no_room",message:"No such room".into()});};
        let records=self.runtime_of(room_id).0;
        if let Some(max)=room.budgets.max_cost {
            let mut spend=Spend::default();
            for record in records.iter().filter(|record|record["kind"]=="bot_run") {spend.add_run(&record["usage"]);}
            if spend.cost_reached(max) {let total=spend.cost.unwrap_or(0.0);self.budget_notice(room_id,&format!("room cost cap reached: ${total:.6} / ${max:.6}"));return Err(BoardError{status:429,code:"budget_exceeded",message:format!("Room \"{}\" has reached its ${max:.6} cost budget",room.name)});}
        }
        let since=now_ms().div_euclid(86_400_000).saturating_mul(86_400_000);
        for member in room.members.iter().filter(|member|direct.contains(&member.id)) {
            let Some(bot)=self.bot(&member.bot_id)else{continue;};
            let spend=self.bot_today(&bot.id,since);
            if let Some(limit)=bot.max_invocations&&spend.invocations_reached(limit as usize) {self.budget_notice(room_id,&format!("{} reached today's invocation cap",bot.name));return Err(BoardError{status:429,code:"budget_exceeded",message:format!("Bot \"{}\" has used all {} invocations today",bot.name,limit)});}
            if let Some(limit)=bot.max_cost&&spend.cost_reached(limit) {self.budget_notice(room_id,&format!("{} reached today's cost cap",bot.name));return Err(BoardError{status:429,code:"budget_exceeded",message:format!("Bot \"{}\" has reached today's ${:.6} cost budget",bot.name,limit)});}
        }
        Ok(())
    }
    fn budget_notice(&self,room_id:&str,text:&str){
        if let Err(error)=self.try_append_records(room_id,vec![json!({"kind":"notice","id":uuid(),"turnId":Value::Null,"level":"error","text":text,"action":{"kind":"raise-budget","roomId":room_id}})]) {eprintln!("awui boards: budget notice could not be recorded: {}",error.message);}
    }

    /// `PATCH /api/rooms/{id}/members/{memberId}`: a seat's own settings (its consultants
    /// today), answered with the room's fresh snapshot.
    pub fn patch_member(&self, room_id: &str, member_id: &str, patch: &serde_json::Map<String, Value>) -> Result<Value, BoardError> {
        if patch.get("enabled").and_then(Value::as_bool)==Some(false)&&self.member_busy(room_id,member_id) {return Err(BoardError{status:409,code:"member_busy",message:"This bot is running; stop the turn before disabling it".into()});}
        let mut rooms = self.rooms.lock().map_err(|_| BoardError { status: 500, code: "internal", message: "The room list is unavailable".to_string() })?;
        let room = rooms.iter_mut().find(|room| room.id == room_id).ok_or_else(|| BoardError { status: 404, code: "no_room", message: "No such room".to_string() })?;
        if let Some(handle)=patch.get("handle").and_then(Value::as_str).map(str::trim).filter(|handle|!handle.is_empty())
            && room.members.iter().any(|other|other.id!=member_id&&other.handle.eq_ignore_ascii_case(handle)) {return Err(BoardError{status:409,code:"handle_taken",message:format!("@{handle} is already used in this room")});}
        if let Some(list) = patch.get("consultants").and_then(Value::as_array) {
            let consultants=list.iter().filter_map(Value::as_str).map(str::to_string).collect::<std::collections::BTreeSet<_>>();
            if consultants.contains(member_id)||consultants.iter().any(|id|!room.members.iter().any(|other|other.id==*id)){return Err(BoardError{status:400,code:"bad_consultants",message:"A consultation allowlist must name other room members; a bot cannot consult itself".into()});}
        }
        let Some(member)=room.members.iter_mut().find(|member|member.id==member_id)else{return Err(BoardError{status:404,code:"unknown_member",message:"No such member in this room".into()});};
        let lead=room.lead_member_id.clone();
        if let Some(handle)=patch.get("handle").and_then(Value::as_str).map(str::trim).filter(|handle|!handle.is_empty()){member.handle=handle.to_string();}
        if let Some(rank)=patch.get("rank").and_then(Value::as_i64){member.rank=rank;}
        if let Some(list)=patch.get("consultants").and_then(Value::as_array){member.consultants=list.iter().filter_map(Value::as_str).map(str::to_string).collect::<std::collections::BTreeSet<_>>().into_iter().collect();}
        if let Some(can_lead)=patch.get("canLead").and_then(Value::as_bool){member.can_lead=can_lead;}
        if let Some(consultable)=patch.get("consultable").and_then(Value::as_bool){member.consultable=consultable;}
        if let Some(enabled)=patch.get("enabled").and_then(Value::as_bool){member.enabled=enabled;}
        if lead.as_deref()==Some(member_id)&&(!member.enabled||!member.can_lead){room.lead_member_id=None;}
        room.updated_at=now_ms();
        let room_view=room.clone();
        drop(rooms);
        self.save_rooms(&room_view)?;
        // The client's patch answers the room itself, not the page snapshot.
        Ok(self.snapshot(&room_view)["room"].clone())
    }

    /// A room's live state as one reply.
    pub fn runtime_of(&self, room_id: &str) -> (Vec<Value>, Option<Value>, Vec<Value>, Vec<Value>, i64) {
        // The turn is read before the records: read after them, a turn ending in between looked done without its last records.
        let (live, held, active, queued, pending, last_event) = {
            let runtime = self.runtime.lock().expect("the room runtime map");
            runtime.get(room_id).map(|state| (state.live_runs.clone(), if self.store.is_none() { state.records.clone() } else { Vec::new() }, state.active.clone(), state.queued.clone(), state.pending.clone(), state.last_event as i64)).unwrap_or_default()
        };
        let mut records = self.store.as_ref().map_or(held, |store| store.read_records(room_id, None, 100_000).unwrap_or_default());
        records.extend(live);
        compose_records(&mut records);
        (records, active, queued, pending, last_event)
    }
    pub fn room_usage(&self, id:&str)->Result<Value,BoardError> {self.require_room(id)?;let records=self.runtime_of(id).0;let mut usage=usage_by_member(records.clone());let totals=usage_of_records(records);if let Some(map)=usage.as_object_mut(){for (key,value)in totals.as_object().into_iter().flat_map(|map|map.iter()){map.insert(key.clone(),value.clone());}}Ok(usage)}

    /// The only entry into a queued turn. A caller starts its driver only when this says to.
    pub fn queue_or_start(&self,room_id:&str,turn:Value)->Result<(bool,Vec<Value>),BoardError>{
        self.require_healthy()?;
        let capacity=self.room(room_id).map_or(20,|room|room.budgets.queue_max);
        let (start,queued)=self.claim_or_queue(room_id,turn.clone(),capacity)?;
        if let Some(client)=turn["clientId"].as_str()
            && let Ok(mut runtime)=self.runtime.lock()
            && let Some(state)=runtime.get_mut(room_id) {
                state.client_turns.retain(|id,_|id!=client);state.client_turns.insert(client.to_string(),turn);
                while state.client_turns.len()>50 {if let Some(id)=state.client_turns.keys().next().cloned(){state.client_turns.remove(&id);}else{break;}}
            }
        self.save_runtime(room_id)?;
        Ok((start,queued))
    }
    fn claim_or_queue(&self,room_id:&str,turn:Value,capacity:usize)->Result<(bool,Vec<Value>),BoardError>{
        let mut runtime=self.runtime.lock().map_err(|_|BoardError{status:500,code:"internal",message:"The room runtime is unavailable".into()})?;
        let state=runtime.entry(room_id.to_string()).or_default();
        if state.active.is_none() {
            state.active=Some(turn);state.stop=Some(Arc::new(AtomicBool::new(false)));state.active_chat=None;
            return Ok((true,state.queued.clone()));
        }
        if state.queued.len()>=capacity{return Err(BoardError{status:409,code:"queue_full",message:"This room's queue is full; stop it or wait for a turn to finish".into()});}
        state.queued.push(turn);Ok((false,state.queued.clone()))
    }
    /// Finish one running turn and atomically claim its successor. Stale workers are ignored.
    pub fn begin_turn(&self,room_id:&str,turn:&Value,stop:Arc<AtomicBool>)->bool{
        let Ok(mut runtime)=self.runtime.lock()else{return false;};
        // Begin only the turn queue_or_start claimed.
        let Some(state)=runtime.get_mut(room_id)else{return false;};
        // The driver is starting this turn now: snapshots and SSE must agree before its bot starts.
        state.active=Some(turn.clone());
        state.stop=Some(stop.clone());state.active_turn_id=turn["id"].as_str().map(str::to_string);true
    }
    fn finish_client_turn(&self,room_id:&str,turn:&Value){
        let Ok(mut runtime)=self.runtime.lock()else{return;};let Some(state)=runtime.get_mut(room_id)else{return;};
        if let Some(client)=state.active.as_ref().and_then(|active|active["clientId"].as_str().map(str::to_string)) {state.client_turns.insert(client,turn.clone());while state.client_turns.len()>50 {if let Some(id)=state.client_turns.keys().next().cloned(){state.client_turns.remove(&id);}else{break;}}}
    }
    pub fn client_retry(&self,room_id:&str,client:&str)->Option<Value>{self.runtime.lock().ok()?.get(room_id)?.client_turns.get(client).cloned()}
    pub fn finish_and_take(&self,room_id:&str,turn_id:&str,stopped:bool)->Option<Value>{
        let finished=self.runtime_of(room_id).1;
        if let Some(mut current)=finished {
            current["endedAt"]=json!(now_ms());current["state"]=json!(if stopped{"stopped"}else{"done"});
            self.finish_client_turn(room_id,&current);self.emit_turn(room_id,current.clone());
        }
        let next={
            let mut runtime=self.runtime.lock().ok()?;
            let state=runtime.get_mut(room_id)?;
            if state.active.as_ref().and_then(|turn|turn["id"].as_str())!=Some(turn_id){return None;}
            let mut next=if stopped{state.queued.clear();None}else if state.queued.is_empty(){None}else{Some(state.queued.remove(0))};
            if let Some(next)=next.as_mut(){next["invocationCount"]=json!(0);next["consultCount"]=json!(0);next["startedAt"]=Value::Null;next["endedAt"]=Value::Null;}
            state.active=next.clone();state.stop=next.is_some().then(||Arc::new(AtomicBool::new(false)));state.active_chat=None;
            state.active_turn_id=next.as_ref().and_then(|turn|turn["id"].as_str().map(str::to_string));
            if state.active.is_none(){state.pending.clear();}next
        };
        let _=self.save_runtime(room_id);
        self.emit_room(room_id,json!({"type":"queue","queued":self.queue_of(room_id)}));
        next
    }

    pub fn attach_chats(self:&mut Self,chats:Arc<awui_harness::chats::Chats>){let _=self.chats.set(chats);}
    pub fn dispose_membership(&self,room_id:&str,member_id:&str){
        let Some(room)=self.room(room_id)else{return;};
        let Some(native)=room.members.iter().find(|member|member.id==member_id).and_then(|member|member.native_session.clone())else{return;};
        let Some(chat)=self.chats.get().and_then(|chats|chats.live_for(&native.harness_id,&native.native_id))else{return;};
        chat.dispose("The room membership reset its session");
        self.chats.get().map(|chats|chats.remove(&chat.chat_id));
        self.sessions.lock().map(|mut sessions|sessions.retain(|_,candidate|!std::sync::Arc::ptr_eq(candidate,&chat))).ok();
    }
    pub fn abort_active_chats(&self,room_id:&str){
        let Some(room)=self.room(room_id)else{return;};
        let Some(chats)=self.chats.get()else{return;};
        for chat in chats.list().into_iter().filter(|chat|chat.is_hidden()&&chat.status()==awui_harness::chats::Status::Running) {
            let owned=room.members.iter().any(|member|member.native_session.as_ref().is_some_and(|native|native.harness_id==chat.harness_id&&chat.has_session(&native.native_id)));
            if owned {chat.abort();}
        }
    }
    pub fn member_busy(&self,room_id:&str,member_id:&str)->bool {
        self.runtime.lock().ok().is_some_and(|runtime|runtime.get(room_id).is_some_and(|state|state.active.as_ref().and_then(|turn|turn["directMemberIds"].as_array()).is_some_and(|members|members.iter().any(|id|id.as_str()==Some(member_id)))))
    }
    pub fn bot_busy(&self,bot_id:&str)->bool {
        let members=self.rooms().into_iter().filter(|room|!room.archived).flat_map(|room|{let room_id=room.id.clone();room.members.into_iter().filter(move|member|member.bot_id==bot_id).map(move|member|(room_id.clone(),member.id.clone()))}).collect::<Vec<_>>();
        members.iter().any(|(room,member)|self.member_busy(room,member))
    }
    pub fn set_active_chat(&self, room_id: &str, chat: Option<Arc<awui_harness::chats::Chat>>) {
        if let Some(state) = self.runtime.lock().expect("the room runtime map").get_mut(room_id) {
            state.active_chat = chat;
        }
    }

    pub fn stop_flag(&self, room_id: &str) -> Option<Arc<AtomicBool>> {
        self.runtime.lock().ok()?.get(room_id)?.stop.clone()
    }

    pub fn queue_of(&self, room_id: &str) -> Vec<Value> {
        self.runtime.lock().ok().and_then(|runtime| runtime.get(room_id).map(|state| state.queued.clone())).unwrap_or_default()
    }

    pub fn add_pending(&self, room_id: &str, request: Value) {
        if let Some(state) = self.runtime.lock().expect("the room runtime map").get_mut(room_id) {
            if let Some(id)=request.get("id").and_then(Value::as_str) {state.pending.retain(|other|other.get("id").and_then(Value::as_str)!=Some(id));}
            state.pending.push(request.clone());
        }
        self.emit_room(room_id, json!({ "type": "request", "request": request }));
    }

    pub fn remove_pending(&self, room_id: &str, request_id: &str, outcome: &str) {
        if let Some(state) = self.runtime.lock().expect("the room runtime map").get_mut(room_id) {
            state.pending.retain(|request| request.get("id").and_then(Value::as_str) != Some(request_id));
        }
        self.emit_room(room_id, json!({ "type": "request_resolved", "requestId": request_id, "outcome": outcome }));
    }

    /// What `agents::import_legacy` already folded in; an in-memory board keeps none.
    pub fn imported_agents(&self) -> std::collections::BTreeSet<String> { self.store.as_ref().and_then(|store| store.read_imported().ok()).unwrap_or_default() }
    pub fn mark_imported(&self, keys: &std::collections::BTreeSet<String>) -> Result<(), BoardError> { match &self.store { Some(store) => { self.require_healthy()?; store.save_imported(keys) }, None => Ok(()) } }

    pub fn bots(&self) -> Vec<BotRecord> {
        self.bots
            .lock()
            .map(|bots| bots.clone())
            .unwrap_or_default()
    }

    pub fn bot(&self, id: &str) -> Option<BotRecord> {
        self.bots
            .lock()
            .ok()?
            .iter()
            .find(|bot| bot.id == id)
            .cloned()
    }

    pub fn create_bot(
        &self,
        name: &str,
        harness_id: &str,
        patch: &serde_json::Map<String, Value>,
    ) -> Result<BotRecord, BoardError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 80 {
            return Err(invalid("name: must be 1-80 characters"));
        }
        if harness_id.is_empty() || harness_id.len() > 64 {
            return Err(invalid("harnessId: must be 1-64 characters"));
        }
        let mut bots = self.bots.lock().map_err(|_| BoardError {
            status: 500,
            code: "internal",
            message: "The bot list is unavailable".to_string(),
        })?;
        if bots.len() >= MAX_BOTS {
            return Err(BoardError {
                status: 409,
                code: "bot_limit",
                message: "Delete a bot before adding another".to_string(),
            });
        }
        let record = BotRecord {
            id: random_id(8),
            name: name.to_string(),
            harness_id: harness_id.to_string(),
            model: patch
                .get("model")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            thinking_level: patch
                .get("thinkingLevel")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            instructions: patch
                .get("instructions")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            role: patch
                .get("role")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            accent: patch
                .get("accent")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            permission_mode: patch
                .get("permissionMode")
                .and_then(|v| v.as_str())
                .map(str::to_string),
            // Retired: every Awui thread may delegate, so the flag is no longer taken from a request.
            dispatcher: false,
            max_invocations: patch
                .get("maxInvocations")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32),
            preferred_bot_ids: Vec::new(),
            max_cost: None,
            memory_enabled: patch.get("memoryEnabled").and_then(|v| v.as_bool()).unwrap_or(true),
            auto_accept_worklog: patch.get("autoAcceptWorklog").and_then(|v| v.as_bool()).unwrap_or(false),
            tone: patch.get("tone").and_then(|v| v.as_str()).unwrap_or("plain").to_string(),
            agent: { let mut agent = AgentDelegation::default(); agent.apply(patch)?; agent },
            revision: 1,
            created_at: now_ms(),
            updated_at: now_ms(),
        };

        bots.push(record.clone());
        drop(bots);
        self.save_bots()?;
        Ok(record)
    }

    pub fn assert_bot_idle(&self,id:&str)->Result<(),BoardError>{
        if self.bot_busy(id) {return Err(BoardError{status:409,code:"bot_busy",message:"This bot is running; change it after the turn".into()});}
        Ok(())
    }
    pub fn patch_bot(
        &self,
        id: &str,
        patch: &serde_json::Map<String, Value>,
    ) -> Result<BotRecord, BoardError> {
        let mut bots = self.bots.lock().map_err(|_| BoardError {
            status: 500,
            code: "internal",
            message: "The bot list is unavailable".to_string(),
        })?;
        let bot = bots
            .iter_mut()
            .find(|bot| bot.id == id)
            .ok_or_else(|| BoardError {
                status: 404,
                code: "no_bot",
                message: "No such bot".to_string(),
            })?;
        if patch.get("baseRevision").and_then(Value::as_u64).is_some_and(|base| base != u64::from(bot.revision)) { return Err(conflict(bot)); }
        let before = bot.clone();
        if let Some(name) = patch
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            bot.name = name.chars().take(80).collect();
        }
        if let Some(instructions) = patch.get("instructions").and_then(|v| v.as_str()) {
            bot.instructions = instructions.to_string();
        }
        if let Some(role) = patch.get("role").and_then(|v| v.as_str()) {
            bot.role = role.to_string();
        }
        if let Some(model) = patch.get("model") {
            bot.model = model.as_str().map(str::to_string);
        }
        if let Some(value) = patch.get("thinkingLevel") { bot.thinking_level = value.as_str().map(str::to_string); }
        if let Some(value) = patch.get("accent") { bot.accent = value.as_str().map(str::to_string); }
        if let Some(value) = patch.get("permissionMode") { bot.permission_mode = value.as_str().map(str::to_string); }
        if let Some(value) = patch.get("preferredBotIds").and_then(Value::as_array) { bot.preferred_bot_ids = value.iter().filter_map(Value::as_str).map(str::to_string).collect(); }
        if let Some(value) = patch.get("maxCost") { bot.max_cost = value.as_f64(); }
        if let Some(value) = patch.get("maxInvocations") { bot.max_invocations = value.as_u64().map(|n| n as u32); }
        if let Some(value) = patch.get("memoryEnabled").and_then(Value::as_bool) { bot.memory_enabled = value; }
        if let Some(value) = patch.get("autoAcceptWorklog").and_then(Value::as_bool) { bot.auto_accept_worklog = value; }
        if let Some(value) = patch.get("tone").and_then(Value::as_str) { bot.tone = value.to_string(); }
        let mut agent = bot.agent.clone();
        agent.apply(patch)?;
        bot.agent = agent;
        bot.revision += 1;
        bot.updated_at = now_ms();
        let view = bot.clone();
        drop(bots);
        self.remember(before)?;
        self.save();
        Ok(view)
    }

    /// Keep the version a save replaces, newest first, `BOT_HISTORY_KEEP` per bot. A board with no store keeps none.
    fn remember(&self, old: BotRecord) -> Result<(), BoardError> {
        let Some(store) = &self.store else { return Ok(()) };
        let mut history = store.read_history()?;
        let list = history.entry(old.id.clone()).or_default();
        list.insert(0, old);
        list.truncate(BOT_HISTORY_KEEP);
        store.save_history(&history)
    }

    /// `GET /api/bots/{id}/revisions`: a bot's earlier versions, newest first, each with the fields it holds
    /// differently from the bot now (the reference's `botRevisions`).
    pub fn bot_revisions(&self, id: &str) -> Result<Vec<Value>, BoardError> {
        let bot = self.bot(id).ok_or_else(no_bot)?;
        let kept = match &self.store { Some(store) => store.read_history()?.remove(id).unwrap_or_default(), None => Vec::new() };
        Ok(kept.iter().map(|old| json!({"revision": old.revision, "updatedAt": old.updated_at, "changed": changed_fields(old, &bot)})).collect())
    }

    /// Put an earlier version back as a new revision, so the undo is itself undoable. Preferred bots since deleted are dropped.
    pub fn restore_bot(&self, id: &str, revision: u32, base_revision: Option<u64>) -> Result<BotRecord, BoardError> {
        let kept = match &self.store { Some(store) => store.read_history()?.remove(id).unwrap_or_default(), None => Vec::new() };
        let mut bots = self.bots.lock().map_err(|_| BoardError { status: 500, code: "internal", message: "The bot list is unavailable".to_string() })?;
        let known: std::collections::BTreeSet<String> = bots.iter().map(|bot| bot.id.clone()).collect();
        let bot = bots.iter_mut().find(|bot| bot.id == id).ok_or_else(no_bot)?;
        if base_revision.is_some_and(|base| base != u64::from(bot.revision)) { return Err(conflict(bot)); }
        let old = kept.into_iter().find(|old| old.revision == revision).ok_or_else(|| BoardError { status: 404, code: "no_revision", message: format!("No kept revision {revision} of \"{}\"", bot.name) })?;
        let before = bot.clone();
        let mut next = old;
        next.id = before.id.clone();
        next.harness_id = before.harness_id.clone();
        next.created_at = before.created_at;
        next.preferred_bot_ids.retain(|other| other != id && known.contains(other));
        next.revision = before.revision + 1;
        next.updated_at = now_ms();
        *bot = next.clone();
        drop(bots);
        self.remember(before)?;
        self.save();
        Ok(next)
    }

    /// Forget a bot profile. A route that must refuse an in-use bot goes through
    /// `delete_bot`, which is the reference's entry point.
    pub fn remove_bot(&self, id: &str) -> bool {
        let gone = self
            .bots
            .lock()
            .map(|mut bots| {
                let before = bots.len();
                bots.retain(|bot| bot.id != id);
                bots.len() != before
            })
            .unwrap_or(false);
        if gone {
            self.save();
            // Its kept versions go with it, like its memory: a deletion the person believes clears it.
            if let Some(store) = &self.store {
                if let Ok(mut history) = store.read_history() { if history.remove(id).is_some() { let _ = store.save_history(&history); } }
            }
            let memory = self.memory.clone();
            let bot_id = id.to_string();
            if tokio::runtime::Handle::try_current().is_ok() { tokio::spawn(async move { let _ = memory.forget_bot(&bot_id).await; }); }
        }
        gone
    }

    /// `DELETE /api/bots/{id}`: a bot a room seats is refused, so a room can never
    /// name a profile that no longer exists.
    pub fn delete_bot(&self, id: &str) -> Result<(), BoardError> {
        let rooms = self.rooms.lock().map(|rooms| rooms.clone()).unwrap_or_default();
        let bot = self.bot(id).ok_or_else(|| BoardError {
            status: 404,
            code: "no_bot",
            message: "No such bot".to_string(),
        })?;
        let used_by = rooms
            .iter()
            .filter(|room| room.members.iter().any(|member| member.bot_id == id))
            .count();
        if used_by > 0 {
            return Err(BoardError {
                status: 409,
                code: "bot_in_use",
                message: format!(
                    "\"{}\" is a member of {used_by} room{}; remove it there first",
                    bot.name,
                    if used_by == 1 { "" } else { "s" }
                ),
            });
        }
        self.remove_bot(id);
        Ok(())
    }

    pub fn rooms(&self) -> Vec<RoomRecord> {
        self.rooms
            .lock()
            .map(|rooms| rooms.clone())
            .unwrap_or_default()
    }

    pub fn room(&self, id: &str) -> Option<RoomRecord> {
        self.rooms
            .lock()
            .ok()?
            .iter()
            .find(|room| room.id == id)
            .cloned()
    }

    pub fn create_room(
        &self,
        name: &str,
        topic: Option<&str>,
        workspace_id: &str,
        workspace_name: &str,
        workspace_path: &str,
        members: &[MemberRecord],
    ) -> Result<RoomRecord, BoardError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(invalid("name: must be 1-100 characters"));
        }
        if workspace_id.is_empty() || workspace_id.len() > 128 {
            return Err(invalid("workspaceId: must be 1-128 characters"));
        }
        if members.is_empty() {
            return Err(invalid("members: a room needs at least one member"));
        }
        let mut rooms = self.rooms.lock().map_err(|_| BoardError {
            status: 500,
            code: "internal",
            message: "The room list is unavailable".to_string(),
        })?;
        if rooms.len() >= MAX_ROOMS {
            return Err(BoardError {
                status: 409,
                code: "room_limit",
                message: "Archive a room before adding another".to_string(),
            });
        }
        let members: Vec<MemberRecord> = members
            .iter()
            .enumerate()
            .map(|(index, member)| MemberRecord {
                id: if member.id.is_empty() {
                    random_id(6)
                } else {
                    member.id.clone()
                },
                rank: if member.rank == 0 {
                    index as i64
                } else {
                    member.rank
                },
                ..member.clone()
            })
            .collect();
        let room = RoomRecord {
            id: random_id(8),
            name: name.to_string(),
            topic: topic.map(str::to_string),
            workspace_id: workspace_id.to_string(),
            workspace_name: workspace_name.to_string(),
            workspace_path: workspace_path.to_string(),
            archived: false,
            // The first member leads by default; otherwise the first member eligible to lead does.
            lead_member_id: members.first().filter(|member|member.can_lead).map(|member|member.id.clone()).or_else(||members.iter().find(|member|member.can_lead).map(|member|member.id.clone())),
            budgets: RoomBudgets::default(),
            tombstones: Vec::new(),
            members,
            created_at: now_ms(),
            updated_at: now_ms(),
        };
        rooms.push(room.clone());
        drop(rooms);
        self.save_rooms(&room)?;
        self.save_runtime(&room.id)?;
        Ok(room)
    }

    pub fn patch_room(
        &self,
        id: &str,
        patch: &serde_json::Map<String, Value>,
    ) -> Result<RoomRecord, BoardError> {
        let mut rooms = self.rooms.lock().map_err(|_| BoardError {
            status: 500,
            code: "internal",
            message: "The room list is unavailable".to_string(),
        })?;
        let room = rooms
            .iter_mut()
            .find(|room| room.id == id)
            .ok_or_else(|| BoardError {
                status: 404,
                code: "no_room",
                message: "No such room".to_string(),
            })?;
        if let Some(name) = patch
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            room.name = name.chars().take(100).collect();
        }
        if let Some(topic) = patch.get("topic") {
            room.topic = topic.as_str().map(str::to_string);
        }
        if let Some(lead)=patch.get("leadMemberId") {
            let member=lead.as_str().and_then(|id|room.members.iter().find(|member|member.id==id));
            match member {
                Some(member) if member.enabled && member.can_lead=>room.lead_member_id=Some(member.id.clone()),
                Some(member)=>return Err(BoardError{status:400,code:"bad_lead",message:format!("@{} cannot be the lead",member.handle)}),
                None=>return Err(BoardError{status:400,code:"unknown_member",message:"That bot is not a member of this room".into()}),
            }
        }
        if let Some(archived) = patch.get("archived").and_then(|v| v.as_bool()) {
            if archived && self.runtime_of(id).1.is_some(){return Err(BoardError{status:409,code:"busy",message:"Stop the room's turn before archiving it".into()});}
            room.archived = archived;
        }
        if let Some(max_cost)=patch.get("maxCost").or_else(||patch.get("budgets").and_then(|budgets|budgets.get("maxCost"))) {
            if !max_cost.is_null() && max_cost.as_f64().is_none_or(|cost|!cost.is_finite()||cost<0.0) {return Err(BoardError{status:400,code:"invalid_request",message:"maxCost must be a non-negative amount or null".into()});}
            room.budgets.max_cost=max_cost.as_f64();
        }
        if let Some(patch)=patch.get("budgets").or_else(||patch.get("queue")).and_then(Value::as_object) {
            for key in ["maxDirectResponders","maxConsultRequests","maxInvocations","maxInvocationsPerMember","turnWallClockMs","queueMax"] {
                let Some(value)=patch.get(key)else{continue;};
                if value.as_u64().is_none(){return Err(BoardError{status:400,code:"invalid_request",message:format!("{key} must be a non-negative integer")});}
            }
            if let Some(value)=patch.get("maxDirectResponders").and_then(Value::as_u64){room.budgets.max_direct_responders=value as usize;}
            if let Some(value)=patch.get("maxConsultRequests").and_then(Value::as_u64){room.budgets.max_consult_requests=value as usize;}
            if let Some(value)=patch.get("maxInvocations").and_then(Value::as_u64){room.budgets.max_invocations=value as usize;}
            if let Some(value)=patch.get("maxInvocationsPerMember").and_then(Value::as_u64){room.budgets.max_invocations_per_member=value as usize;}
            if let Some(value)=patch.get("turnWallClockMs").and_then(Value::as_u64){room.budgets.turn_wall_clock_ms=value;}
            if let Some(value)=patch.get("queueMax").and_then(Value::as_u64){room.budgets.queue_max=value as usize;}
        }
        let view = room.clone();
        drop(rooms);
        self.save_rooms(&view)?;
        Ok(view)
    }

    pub fn session_for_request(&self,request_id:&str)->Option<Arc<awui_harness::chats::Chat>> {let invocation=request_id.split_once(':').map(|(invocation,_)|invocation)?;self.sessions.lock().ok()?.get(invocation).cloned()}
    pub fn remember_invocation(&self,invocation:&str,chat:Arc<awui_harness::chats::Chat>){if let Ok(mut rooms)=self.sessions.lock(){rooms.insert(invocation.into(),chat);}}
    pub fn forget_invocation(&self,invocation:&str){if let Ok(mut rooms)=self.sessions.lock(){rooms.remove(invocation);}}

    /// A room as the overview stream carries it: the one row a sidebar lists, small enough
    /// to send on every change. Live status comes from the room scheduler, not a chat.
    pub fn emit_turn(&self,room_id:&str,turn:Value){
        if let Ok(mut runtime)=self.runtime.lock()
            && let Some(active)=runtime.get_mut(room_id).and_then(|state|state.active.as_mut())
            && active["id"]==turn["id"] {*active=turn.clone();}
        self.emit_room(room_id,json!({"type":"turn","turn":turn}));
    }
pub fn start_live(&self,room_id:&str,record:Value){
        if let Ok(mut runtime)=self.runtime.lock()
            && let Some(state)=runtime.get_mut(room_id) {
            if let Some(index)=state.live_runs.iter().position(|other|other["id"]==record["id"]) {state.live_runs[index]=record.clone();}else{state.live_runs.push(record.clone());}
            while state.live_runs.len()>100{state.live_runs.remove(0);}
        }
        self.emit_room(room_id,json!({"type":"record","record":record}));
    }
    pub fn append_settled(&self,room_id:&str,record:Value)->Result<Value,BoardError>{
        let id=record["id"].as_str().unwrap_or("").to_string();
        let result=self.try_append_records(room_id,vec![record]).and_then(|records|records.into_iter().next().ok_or_else(||BoardError{status:500,code:"board_store_write",message:"The run was not recorded".into()}));
        if let Ok(mut runtime)=self.runtime.lock() {if let Some(state)=runtime.get_mut(room_id){state.live_runs.retain(|record|record["id"].as_str()!=Some(id.as_str()));}}
        result
    }
    pub fn history_after(&self,room_id:&str,seq:i64)->Result<Vec<Value>,BoardError>{let records=self.store.as_ref().map_or_else(||Ok(self.runtime_of(room_id).0),|store|store.read_records(room_id,None,100_000));records.map(|records|records.into_iter().filter(|record|record["kind"]!="user"&&record["seq"].as_i64().unwrap_or(0)>seq).collect())}
    pub fn summary(&self, room: &RoomRecord) -> Value {
        let lead = room
            .members
            .iter()
            .find(|member| member.can_lead)
            .map(|member| member.handle.clone());
        let (records,active,queued,pending,_)=self.runtime_of(&room.id);
        let activity=records.last().and_then(|record|record["at"].as_i64()).unwrap_or(0);
        json!({
            "id": room.id,"name": room.name,"topic": room.topic,"archived": room.archived,"workspaceId": room.workspace_id,
            "leadName": lead,"memberCount": room.members.len(),"botIds": room.members.iter().map(|member| member.bot_id.clone()).collect::<Vec<_>>(),
            "status": if !pending.is_empty(){"waiting"}else if active.is_some(){"running"}else if !queued.is_empty(){"queued"}else{"idle"},
            "pendingCount": pending.len(),"lastActivityAt":if activity>0{json!(activity)}else{Value::Null},"usage":usage_of_records(records),
        })
    }

    /// A room as the page opens it: its info, no records yet, its members' usage.
    pub fn snapshot(&self, room: &RoomRecord) -> Value {
        let members: Vec<Value> = room
            .members
            .iter()
            .map(|member| {
                let bot = self.bot(&member.bot_id);
                json!({
                    "id": member.id,
                    "botId": member.bot_id,
                    "name": bot.as_ref().map(|b| b.name.clone()).unwrap_or_else(|| member.handle.clone()),
                    "handle": member.handle,
                    "rank": member.rank,
                    "canLead": member.can_lead,
                    "consultable": member.consultable,
                    "consultants": member.consultants,
                    "enabled": member.enabled,
                    "accent": bot.as_ref().and_then(|b| b.accent.clone()),
                    "harnessId": bot.as_ref().map(|b| b.harness_id.clone()).unwrap_or_default(),
                    "model": bot.as_ref().and_then(|b| b.model.clone()),
                    "thinkingLevel": bot.as_ref().and_then(|b| b.thinking_level.clone()),
                    "role": bot.as_ref().map(|b| b.role.clone()).unwrap_or_default(),
                    "permissionMode": bot.as_ref().and_then(|b| b.permission_mode.clone()),
                })
            })
            .collect();
        // One read: a turn ending between two of them showed a finished room without its last records.
        let (records, active, queued, pending, last_event_id) = self.runtime_of(&room.id);
        json!({
            "room": {
                "id": room.id,
                "name": room.name,
                "topic": room.topic,
                "workspaceId": room.workspace_id,
                "workspaceName": room.workspace_name,
                "archived": room.archived,
                "leadMemberId": room.lead_member_id,
                "members": members,
                "budgets": room.budgets,
            },
            "usage": usage_of_records(records.clone()),
            "records": records,
            "activeTurn": active,
            "queued": queued,
            "pending": pending,
            "lastEventId": last_event_id,
        })
    }

    /// The room a route names, or the reference's `no_room` refusal.
    fn require_room(&self, room_id: &str) -> Result<RoomRecord, BoardError> {
        self.room(room_id).ok_or_else(|| BoardError {
            status: 404,
            code: "no_room",
            message: "No such room".to_string(),
        })
    }

    fn unknown_member() -> BoardError {
        BoardError {
            status: 404,
            code: "unknown_member",
            message: "No such member in this room".to_string(),
        }
    }

    /// `DELETE /api/rooms/{id}/members/{memberId}`: the seat leaves, and every
    /// other seat stops consulting it.
    pub fn add_member(&self,room_id:&str,bot_id:&str,handle:&str,patch:&serde_json::Map<String,Value>)->Result<RoomRecord,BoardError>{
        let mut room=self.require_room(room_id)?;
        if room.archived{return Err(BoardError{status:409,code:"room_archived",message:"This room is archived; add members to an active room".into()});}
        if room.members.len()>=12{return Err(BoardError{status:409,code:"room_full",message:"A room holds at most 12 bots".into()});}
        let handle=handle.trim();
        if handle.is_empty()||handle.chars().count()>32||!handle.chars().all(|c|c.is_ascii_alphanumeric()||matches!(c,'_'|'-')){return Err(invalid("handle uses 1-32 letters, digits, '_' or '-'"));}
        if room.members.iter().any(|member|member.handle.eq_ignore_ascii_case(handle)){return Err(BoardError{status:409,code:"handle_taken",message:format!("@{handle} is already used in this room")});}
        let bot=self.bot(bot_id).ok_or_else(||BoardError{status:404,code:"no_bot",message:"No such bot".into()})?;
        let consultants=patch.get("consultants").and_then(Value::as_array).map(|rows|rows.iter().filter_map(Value::as_str).map(str::to_string).collect::<std::collections::BTreeSet<_>>()).unwrap_or_default();
        if consultants.iter().any(|id|!room.members.iter().any(|member|member.id==*id)){return Err(BoardError{status:400,code:"bad_consultants",message:"A consultation allowlist names a member that is not in this room".into()});}
        let next_rank=patch.get("rank").and_then(Value::as_i64).unwrap_or_else(||room.members.iter().map(|member|member.rank).max().unwrap_or(-1).saturating_add(1));
        let can_lead=patch.get("canLead").and_then(Value::as_bool).unwrap_or(false);
        room.members.push(MemberRecord{id:random_id(6),bot_id:bot.id,handle:handle.to_string(),rank:next_rank,can_lead,consultable:patch.get("consultable").and_then(Value::as_bool).unwrap_or(true),consultants:consultants.into_iter().collect(),enabled:true,native_session:None,delivered_seq:0,session_revision:0});
        if room.lead_member_id.is_none() {room.lead_member_id=room.members.iter().find(|member|member.can_lead&&member.enabled).map(|member|member.id.clone());}
        room.updated_at=now_ms();
        self.write_room(room.clone())?;
        Ok(room)
    }
    pub fn remove_member(&self, room_id: &str, member_id: &str) -> Result<Value, BoardError> {
        if self.member_busy(room_id,member_id){return Err(BoardError{status:409,code:"member_busy",message:"This bot is running; stop the turn before removing it".into()});}
        let mut room = self.require_room(room_id)?;
        let at = room
            .members
            .iter()
            .position(|member| member.id == member_id)
            .ok_or_else(Self::unknown_member)?;
        room.members.remove(at);
        for other in &mut room.members {
            other.consultants.retain(|id| id != member_id);
        }
        self.dispose_membership(room_id,member_id);
        self.write_room(room.clone())?;
        Ok(self.snapshot(&room))
    }

    /// Reset disposes only this room's in-memory writer; its native file stays immutable.
    pub fn reset_member_session(&self, room_id: &str, member_id: &str) -> Result<Value, BoardError> {
        if self.member_busy(room_id,member_id){return Err(BoardError{status:409,code:"member_busy",message:"This bot is running; stop the turn before resetting its session".into()});}
        self.dispose_membership(room_id,member_id);
        let mut room = self.require_room(room_id)?;
        let member = room.members.iter_mut().find(|member| member.id == member_id).ok_or_else(Self::unknown_member)?;
        if let Some(native)=member.native_session.take() {room.tombstones.push(native);}
        member.session_revision+=1;member.delivered_seq=0;room.updated_at=now_ms();
        self.write_room(room.clone())?;
        Ok(self.snapshot(&room))
    }
    pub fn persist_native(&self,room_id:&str,member_id:&str,native:NativeSessionRef)->Result<(),BoardError>{
        let mut room=self.require_room(room_id)?;
        let Some(member)=room.members.iter_mut().find(|member|member.id==member_id)else{return Ok(());};
        member.native_session=Some(native);self.write_room(room)
    }
    pub fn advance_delivered(&self,room_id:&str,member_id:&str,seq:i64)->Result<(),BoardError>{
        let mut room=self.require_room(room_id)?;
        let Some(member)=room.members.iter_mut().find(|member|member.id==member_id)else{return Ok(());};
        if seq<=member.delivered_seq{return Ok(());}
        member.delivered_seq=seq;self.write_room(room)
    }
    pub fn turn_timeout_ms(&self,id:&str)->u64 {self.room(id).map_or(180_000,|room|room.budgets.turn_wall_clock_ms)}
    pub fn reserve_seq(&self,room_id:&str)->i64{
        let mut runtime=self.runtime.lock().expect("the room runtime map");let state=runtime.entry(room_id.to_string()).or_default();state.next_seq+=1;state.next_seq
    }
    pub fn active_room_chat(&self,room_id:&str)->Option<Arc<awui_harness::chats::Chat>>{self.runtime.lock().ok()?.get(room_id)?.active_chat.clone()}

    /// `GET /api/rooms/{id}/history`: the room's record log, newest page first.
    /// The durable log supplies history; the bounded in-memory tail supplies live runs.
    pub fn history(&self, room_id: &str) -> Result<Value, BoardError> {
        self.require_room(room_id)?;
        Ok(json!({ "records": self.runtime_of(room_id).0 }))
    }

    /// Export the durable record log as Markdown, with live running rows excluded.
    pub fn export(&self, room_id: &str) -> Result<String, BoardError> {
        let room = self.require_room(room_id)?;
        let mut lines = vec![format!("# {}", room.name), String::new()];
        if let Some(topic) = room.topic.as_ref().filter(|topic| !topic.is_empty()) {
            lines.push(format!("_{topic}_"));
            lines.push(String::new());
        }
        if !room.workspace_name.is_empty() {
            lines.push(format!("- Workspace: {}", room.workspace_name));
        }
        let lead = room.members.iter().find(|member| member.can_lead);
        lines.push(format!(
            "- Lead: {}",
            lead.map(|member| member.handle.as_str()).unwrap_or("(none)")
        ));
        lines.push(String::new());
        for record in self.runtime_of(room_id).0 {
            match record.get("kind").and_then(Value::as_str) {
                Some("user") => {
                    lines.push(format!("**You:** {}", record.get("text").and_then(Value::as_str).unwrap_or("")));
                    lines.push(String::new());
                }
                Some("bot_run") => {
                    let member = record.get("memberId").and_then(Value::as_str).unwrap_or("");
                    let name = room.members.iter().find(|m| m.id == member).map(|m| m.handle.clone()).unwrap_or_else(|| member.to_string());
                    for item in record.get("items").and_then(Value::as_array).cloned().unwrap_or_default() {
                        if item.get("kind").and_then(Value::as_str) == Some("assistant") {
                            lines.push(format!("**{name}:** {}", item.get("text").and_then(Value::as_str).unwrap_or("")));
                            lines.push(String::new());
                        }
                    }
                }
                Some("notice") => {
                    lines.push(format!("> {}", record.get("text").and_then(Value::as_str).unwrap_or("")));
                    lines.push(String::new());
                }
                _ => {}
            }
        }
        Ok(lines.join("\n"))
    }

    /// Abort the room's current run and cancel every queued turn.
    pub fn stop(&self, room_id: &str) -> Result<(), BoardError> {
        self.require_room(room_id)?;
        let mut runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.entry(room_id.to_string()).or_default();
        state.generation=state.generation.saturating_add(1);
        if let Some(stop) = &state.stop {
            stop.store(true, Ordering::SeqCst);
        }
        if let Some(chat) = &state.active_chat {
            chat.abort();
        }
        // A queued turn behind the one stopped would charge later: it is cancelled with it.
        let cancelled=state.queued.len();
        if !state.queued.is_empty() {
            state.queued.clear();
        }
        if let Some(active) = state.active.as_mut()
            && let Some(object) = active.as_object_mut()
        {
            object.insert("state".to_string(), json!("stopping"));
        }
        drop(runtime);
        self.abort_active_chats(room_id);
        self.emit_room(room_id, json!({ "type": "queue", "queued": [] }));
        self.try_append_records(
            room_id,
            vec![json!({ "kind": "notice", "id": awui_harness::chats::uuid_v4(), "turnId": Value::Null, "level": "info", "text": format!("Stopped {cancelled} queued turn{}; no further bot work will start.",if cancelled==1{""}else{"s"}) })],
        )?;
        self.save_runtime(room_id)
    }

    /// `DELETE /api/rooms/{id}/queue/{turnId}`: the room's queue is empty, so a
    /// named turn is never queued.
    pub fn cancel_queued(&self, room_id: &str, turn_id: &str) -> Result<Value, BoardError> {
        self.require_room(room_id)?;
        let mut runtime = self.runtime.lock().expect("the room runtime map");
        let state = runtime.entry(room_id.to_string()).or_default();
        let before = state.queued.len();
        state.queued.retain(|turn| turn.get("id").and_then(Value::as_str) != Some(turn_id));
        if state.queued.len() == before {
            return Err(BoardError { status: 404, code: "no_turn", message: "That turn is no longer queued".to_string() });
        }
        let queued = state.queued.clone();
        drop(runtime);
        self.save_runtime(room_id)?;
        self.emit_room(room_id, json!({ "type": "queue", "queued": queued }));
        Ok(json!({ "queued": queued }))
    }

    pub fn write_room(&self, room: RoomRecord) -> Result<(),BoardError> {
        if let Ok(mut rooms) = self.rooms.lock()
            && let Some(slot) = rooms.iter_mut().find(|existing| existing.id == room.id)
        {
            *slot = room.clone();
        }
        self.save_rooms(&room)?;
        Ok(())
    }

    fn save(&self) {
        if let Err(error) = self.save_bots() {
            // New callers use `mutate_room` and `create_*` for surfaced errors; legacy
            // accessors keep no silent fallback to a second storage format.
            if let Some(problem)=self.load_problem.as_ref() { let _=problem; }
            eprintln!("awui boards: {}", error.message);
        }
        for room in self.rooms() {
            if let Err(error)=self.save_rooms(&room) { eprintln!("awui boards: {}",error.message); }
        }
    }
}

/// Earlier versions kept per bot, for Restore in its editor.
const BOT_HISTORY_KEEP: usize = 10;

/// The fields a person edits (the wire names), compared to word what an earlier version would change back.
const HISTORY_FIELDS: [&str; 23] = ["name", "model", "thinkingLevel", "instructions", "role", "accent", "permissionMode", "preferredBotIds", "maxCost", "maxInvocations", "memoryEnabled", "autoAcceptWorklog", "tone", "route", "access", "isolation", "followCaller", "fallbackHarness", "maxPerTask", "maxConcurrent", "maxPerSession", "maxDepth", "projects"];

fn changed_fields(old: &BotRecord, now: &BotRecord) -> Vec<&'static str> {
    let (old, now) = (serde_json::to_value(old).unwrap_or_default(), serde_json::to_value(now).unwrap_or_default());
    HISTORY_FIELDS.into_iter().filter(|key| old.get(key).unwrap_or(&Value::Null) != now.get(key).unwrap_or(&Value::Null)).collect()
}

fn no_bot() -> BoardError { BoardError { status: 404, code: "no_bot", message: "No such bot".to_string() } }

fn conflict(bot: &BotRecord) -> BoardError {
    BoardError { status: 409, code: "bot_conflict", message: format!("\"{}\" was saved elsewhere since you opened it (now revision {}); reopen it to see the change", bot.name, bot.revision) }
}

fn migrate_legacy(mut stored: Stored) -> Stored {
    for bot in &mut stored.bots { if bot.updated_at == 0 { bot.updated_at = bot.created_at; } }
    for room in &mut stored.rooms {
        room.workspace_path = if room.workspace_path.is_empty() { ".".into() } else { room.workspace_path.clone() };
        room.workspace_name = if room.workspace_name.is_empty() { std::path::Path::new(&room.workspace_path).file_name().map_or_else(||"project".into(),|name|name.to_string_lossy().into_owned()) } else {room.workspace_name.clone()};
        if room.updated_at == 0 { room.updated_at = room.created_at; }
    }
    stored
}
fn uuid()->String{awui_harness::chats::uuid_v4()}

fn compose_records(records:&mut Vec<Value>){let mut by_id=std::collections::HashMap::new();for record in records.drain(..){let id=record["id"].as_str().unwrap_or("").to_string();by_id.insert(id,record);}let mut values=by_id.into_values().collect::<Vec<_>>();values.sort_by_key(|row|row["seq"].as_i64().unwrap_or(0));*records=values;}
fn empty_usage()->Value{json!({"turns":0,"steps":0,"input":0,"cachedInput":0,"cacheWrite":0,"output":0,"cost":null,"unpriced":0})}
fn add_usage(a:&mut Value,b:&Value){for key in ["turns","steps","input","cachedInput","cacheWrite","output","unpriced"]{a[key]=json!(a[key].as_i64().unwrap_or(0)+b[key].as_i64().unwrap_or(0));}a["cost"]=match (a["cost"].as_f64(),b["cost"].as_f64()) {(Some(left),Some(right))=>json!(left+right),_=>Value::Null};}
fn usage_of_records(records:Vec<Value>)->Value{let mut result=empty_usage();for record in records {if record["kind"]=="bot_run"&&!record["usage"].is_null(){add_usage(&mut result,&record["usage"]);}}result}
fn usage_by_member(records:Vec<Value>)->Value{let mut by_member=serde_json::Map::new();for record in records{if record["kind"]!="bot_run"||record["usage"].is_null(){continue;}let id=record["memberId"].as_str().unwrap_or("").to_string();let usage=by_member.entry(id).or_insert_with(||json!({"memberId":record["memberId"],"totals":empty_usage()}));add_usage(&mut usage["totals"],&record["usage"]);}json!({"byMember":by_member.into_values().collect::<Vec<_>>()})}

#[cfg(test)]
mod tests {
    use super::*;

#[test]
fn an_agent_with_delegation_fields_loads_again_after_a_restart(){
    let root=std::env::temp_dir().join(format!("awui-board-agent-{}",rand::random::<u64>()));
    let board=Board::open(Some(root.join("boards.json")));
    let patch=json!({"route":"Look around first.","access":"write","isolation":"worktree","followCaller":true,"maxDepth":1});
    board.create_bot("Scout","fake",patch.as_object().unwrap()).unwrap();
    drop(board);
    let restarted=Board::open(Some(root.join("boards.json")));
    assert!(restarted.require_healthy().is_ok(),"restart load error {:?}",restarted.load_problem);
    let scout=restarted.bots().into_iter().find(|bot|bot.name=="Scout").expect("the agent is still there");
    assert_eq!((scout.agent.route.as_deref(),scout.agent.isolation.as_deref(),scout.agent.max_depth),(Some("Look around first."),Some("worktree"),Some(1)));
    let _=std::fs::remove_dir_all(root);
}

#[test]
fn a_bot_keeps_its_earlier_versions_restores_one_and_refuses_a_stale_save(){
    let root=std::env::temp_dir().join(format!("awui-board-history-{}",rand::random::<u64>()));
    let board=Board::open(Some(root.join("boards.json")));
    let scout=board.create_bot("Scout","fake",json!({"instructions":"Look first."}).as_object().unwrap()).unwrap();
    board.patch_bot(&scout.id,json!({"instructions":"Look twice.","route":"A map of the repo is needed.","baseRevision":1}).as_object().unwrap()).unwrap();
    assert_eq!(board.patch_bot(&scout.id,json!({"model":"fake/slow","baseRevision":1}).as_object().unwrap()).unwrap_err().code,"bot_conflict");
    let kept=board.bot_revisions(&scout.id).unwrap();
    assert_eq!((kept.len(),kept[0]["revision"].as_u64(),kept[0]["changed"].clone()),(1,Some(1),json!(["instructions","route"])));
    assert_eq!(board.restore_bot(&scout.id,1,Some(1)).unwrap_err().code,"bot_conflict");
    let restored=board.restore_bot(&scout.id,1,Some(2)).unwrap();
    assert_eq!((restored.instructions.as_str(),restored.agent.route.as_deref(),restored.revision),("Look first.",None,3));
    drop(board);
    // The versions are on disk: a restart still offers them, the undo itself among them.
    let restarted=Board::open(Some(root.join("boards.json")));
    let revisions:Vec<u64>=restarted.bot_revisions(&scout.id).unwrap().iter().filter_map(|r|r["revision"].as_u64()).collect();
    assert_eq!(revisions,vec![2,1]);
    assert_eq!(restarted.restore_bot(&scout.id,9,None).unwrap_err().code,"no_revision");
    assert!(restarted.remove_bot(&scout.id));
    assert!(restarted.store.as_ref().unwrap().read_history().unwrap().is_empty(),"a deleted bot's versions go with it");
    let _=std::fs::remove_dir_all(root);
}

#[test]
fn restarting_persists_an_interruption_without_resuming_the_turn(){
    let root=std::env::temp_dir().join(format!("awui-board-restart-{}",rand::random::<u64>()));
    let board=Board::open(Some(root.join("boards.json")));
    let member=MemberRecord{id:"member1".into(),bot_id:"bot1".into(),handle:"atlas".into(),rank:0,can_lead:true,consultable:true,consultants:vec![],enabled:true,native_session:None,delivered_seq:0,session_revision:0};
    let room=board.create_room("Research",None,"ws","project",root.to_str().unwrap(),&[member]).unwrap();
    let id=room.id.clone();
    board.try_append_records(&id,vec![json!({"kind":"user","id":"user-1","turnId":"turn1","text":"slow","mentions":[]})]).unwrap();
    let (start,queued)=board.queue_or_start(&id,json!({"id":"turn1","state":"running","text":"slow","mentions":[],"directMemberIds":["member1"],"queuedAt":1,"startedAt":1,"endedAt":null,"invocationCount":0,"consultCount":0})).unwrap();assert!(start);assert!(queued.is_empty());drop(board);
    let restarted=Board::open(Some(root.join("boards.json")));
    assert!(restarted.room(&id).is_some(),"restart has no room: {:?}; index {}",restarted.load_problem,std::fs::read_to_string(root.join("boards/rooms.json")).unwrap_or_default());
    let snapshot=restarted.snapshot(&room);
    assert!(restarted.require_healthy().is_ok(),"restart load error {:?}",restarted.load_problem);
    assert!(snapshot["activeTurn"].is_null());assert!(snapshot["queued"].as_array().unwrap().is_empty());
    assert!(snapshot["records"].as_array().unwrap().iter().any(|row|row["text"].as_str().is_some_and(|text|text.contains("interrupted by a server restart"))),"{snapshot:?}");
    assert_eq!(snapshot["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="bot_run").count(),0);
    assert!(!std::fs::read_to_string(root.join("boards/rooms").join(&id).join("runtime.json")).unwrap().contains("turn1"),"stale active turn survived restart");
    drop(restarted);
    let board=Board::open(Some(root.join("boards.json")));
    board.queue_or_start(&id,json!({"id":"turn1","state":"running","text":"slow","mentions":[],"directMemberIds":["member1"],"queuedAt":1,"startedAt":1,"endedAt":null,"invocationCount":0,"consultCount":0})).unwrap();
    board.queue_or_start(&id,json!({"id":"queued-turn","state":"queued","text":"do not run me","mentions":[] ,"clientId":"repeat", "queuedAt":2,"invocationCount":0,"consultCount":0})).unwrap();
    drop(board);
    let restarted=Board::open(Some(root.join("boards.json")));
    let snapshot=restarted.snapshot(&room);
    assert!(snapshot["records"].as_array().unwrap().iter().any(|row|row["turnId"]=="queued-turn"&&row["text"].as_str().is_some_and(|text|text.contains("A queued turn was interrupted"))),"the queued turn is interrupted explicitly, not silently restored: {snapshot}");
    assert_eq!(restarted.client_retry(&id,"repeat").unwrap()["state"],"interrupted");
    let stored: Value = serde_json::from_str(&std::fs::read_to_string(root.join("boards/rooms").join(&id).join("runtime.json")).unwrap()).unwrap();
    assert_eq!(stored["queue"].as_array().unwrap().len(),0,"the durable queue is drained; the client id still maps to the interrupted turn, not a repeat");
    drop(restarted);
    let again=Board::open(Some(root.join("boards.json")));assert_eq!(again.snapshot(&room)["records"].as_array().unwrap().iter().filter(|row|row["kind"]=="notice").count(),2,"one restart must not repeat either interruption");
}

#[test]
fn durable_queue_is_capped_and_cancellation_is_reversible_by_a_new_turn(){
    let board=Board::open(None);
    let member=MemberRecord{id:String::new(),bot_id:"bot1".into(),handle:"atlas".into(),rank:0,can_lead:true,consultable:true,consultants:vec![],enabled:true,native_session:None,delivered_seq:0,session_revision:0};
    board.create_bot("Atlas","fake",&serde_json::Map::new()).unwrap();
    let room=board.create_room("Research",None,"ws","project","/tmp",&[member]).unwrap();let id=room.id.clone();
    let first=json!({"id":"one"});assert!(board.queue_or_start(&id,first.clone()).unwrap().0);
    for n in 0..20 {board.queue_or_start(&id,json!({"id":format!("q{n}")})).unwrap();}
    let error=board.queue_or_start(&id,json!({"id":"overflow"})).unwrap_err();assert_eq!(error.code,"queue_full");assert_eq!(board.cancel_queued(&id,"q0").unwrap()["queued"].as_array().unwrap().len(),19);
    board.finish_and_take(&id,"one",true);assert!(board.queue_or_start(&id,first).unwrap().0);
}

    #[test]
    fn a_room_keeps_its_members_and_lead() {
        let board = Board::open(None);
        let bot = board
            .create_bot("Contract Bot", "fake", &serde_json::Map::new())
            .unwrap();
        let members = vec![MemberRecord {
            id: String::new(),
            bot_id: bot.id.clone(),
            handle: "lead".to_string(),
            rank: 0,
            can_lead: true,
            consultable: false,
            enabled: true, native_session: None, delivered_seq: 0, session_revision: 0,
            consultants: vec![],
        }];
        let room = board
            .create_room("Contract room", None, "w1", "proj", "/proj", &members)
            .unwrap();
        let snapshot = board.snapshot(&room);
        assert_eq!(snapshot["room"]["members"][0]["handle"], "lead");
        assert!(snapshot["room"]["leadMemberId"].is_string());
    }

    /// A room with one bot seated, for the ownership tests below.
    fn seated(board: &Board) -> (String, String, String) {
        let bot = board
            .create_bot("Seat", "fake", &serde_json::Map::new())
            .unwrap();
        let members = vec![MemberRecord {
            id: String::new(),
            bot_id: bot.id.clone(),
            handle: "lead".to_string(),
            rank: 0,
            can_lead: true,
            consultable: true,
            enabled: true, native_session: None, delivered_seq: 0, session_revision: 0,
            consultants: vec![],
        }];
        let room = board.create_room("R", None, "w1", "proj", "/proj", &members).unwrap();
        let member_id = room.members[0].id.clone();
        (bot.id, room.id, member_id)
    }

    #[test]
    fn a_seated_bot_cannot_be_deleted() {
        let board = Board::open(None);
        let (bot_id, _, _) = seated(&board);
        let refusal = board.delete_bot(&bot_id).unwrap_err();
        assert_eq!((refusal.status, refusal.code), (409, "bot_in_use"));
        assert!(board.bot(&bot_id).is_some(), "the refused bot is still there");
    }

    #[test]
    fn a_bot_no_room_seats_is_deleted() {
        let board = Board::open(None);
        let bot = board
            .create_bot("Free", "fake", &serde_json::Map::new())
            .unwrap();
        assert!(board.delete_bot(&bot.id).is_ok());
        assert!(board.bot(&bot.id).is_none());
    }

    #[test]
    fn a_member_leaves_and_stops_being_consulted() {
        let board = Board::open(None);
        let (_, room_id, member_id) = seated(&board);
        let view = board.remove_member(&room_id, &member_id).unwrap();
        assert_eq!(view["room"]["members"].as_array().map(Vec::len), Some(0));
        assert!(
            board.room(&room_id).unwrap().members.is_empty(),
            "the seat is gone from the stored room"
        );
    }

    #[test]
    fn an_unknown_member_is_refused_the_reference_way() {
        let board = Board::open(None);
        let (_, room_id, _) = seated(&board);
        for refusal in [
            board.remove_member(&room_id, "nobody").unwrap_err(),
            board.reset_member_session(&room_id, "nobody").unwrap_err(),
        ] {
            assert_eq!((refusal.status, refusal.code), (404, "unknown_member"));
        }
    }

    #[test]
    fn the_room_extras_answer_from_the_rooms_own_state() {
        let board = Board::open(None);
        let (_, room_id, _) = seated(&board);
        assert_eq!(board.history(&room_id).unwrap()["records"], json!([]));
        let markdown = board.export(&room_id).unwrap();
        assert!(markdown.starts_with("# R"), "the export opens with the room name: {markdown:?}");
        assert!(markdown.contains("- Lead: lead"), "{markdown:?}");
        assert!(board.stop(&room_id).is_ok());
        assert_eq!(
            board.cancel_queued(&room_id, "t1").unwrap_err().code,
            "no_turn"
        );
    }

    #[test]
    fn a_room_route_on_an_unknown_room_says_no_room() {
        let board = Board::open(None);
        let refusal = board.history("missing").unwrap_err();
        assert_eq!((refusal.status, refusal.code), (404, "no_room"));
    }

    #[test]
    fn today_sums_priced_runs_beside_unpriced_ones_and_ignores_yesterday() {
        let board = Board::open(None);
        let (bot_id, room_id, member_id) = seated(&board);
        let now = now_ms();
        let run = |id: &str, at: i64, cost: Value| json!({"kind":"bot_run","id":id,"at":at,"turnId":format!("t-{id}"),"memberId":member_id.clone(),"invocationId":format!("i-{id}"),"status":"done","model":"fake/echo","items":[],"usage":{"cost":cost}});
        board.append_records(&room_id, vec![
            run("old", 1, json!(9.0)),
            run("priced", now, json!(0.04)),
            run("unpriced", now, Value::Null),
            run("after", now, json!(0.01)),
        ]);
        let spend = board.bot_today(&bot_id, now - 1_000);
        assert_eq!(spend, Spend { cost: Some(0.05), runs: 3 }, "yesterday stays out, unpriced counts a run, and a later priced run still adds");
        assert!(spend.cost_reached(0.05));
        assert!(!spend.cost_reached(0.06));
        assert!(spend.invocations_reached(3));
    }
}
