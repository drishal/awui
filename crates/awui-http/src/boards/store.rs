//! Board's strict durable store, deliberately stronger than side-feature state files.
//!
//! Config writes are atomic; user/bot records append and sync before acknowledgement.
//! A future schema or malformed indexed room is an error, never an empty replacement.
use std::{collections::HashMap,fs,io::{Error,Write},path::{Path,PathBuf}};
use serde_json::{Map,Value,json};

use super::{BoardError,BotRecord,RoomRecord};

pub const BOARD_STORE_VERSION:u32=1;

#[derive(Debug,Default)]
pub struct Contents {pub bots:Vec<BotRecord>,pub rooms:Vec<RoomRecord>,pub runtimes:HashMap<String,StoredRuntime>}

#[derive(Debug)]
pub struct BoardStore { dir:PathBuf }

pub type StoredRuntime=Value;

fn corrupt(message:impl Into<String>)->BoardError {BoardError{status:500,code:"board_store_corrupt",message:format!("The Board store cannot be read: {}",message.into())}}
fn write_error(error:Error)->BoardError {BoardError{status:500,code:"board_store_write",message:format!("The Board store could not be written: {error}")}}
fn read_error(error:Error)->BoardError {BoardError{status:500,code:"board_store_read",message:format!("The Board store could not be read: {error}")}}
fn valid_id(id:&str)->bool{!id.is_empty()&&id.len()<=64&&id.chars().all(|c|c.is_ascii_alphanumeric()||matches!(c,'_'|'-'))}
fn required<'a>(raw:&'a Map<String,Value>,key:&str,room:&str)->Result<&'a Value,BoardError>{raw.get(key).ok_or_else(||corrupt(format!("{room} has no {key}")))}
fn text(raw:&Map<String,Value>,key:&str,max:usize,nullable:bool,room:&str)->Result<(),BoardError>{
    let value=required(raw,key,room)?;if nullable&&value.is_null(){return Ok(());}let Some(value)=value.as_str()else{return Err(corrupt(format!("{room}'s {key} must be text")))};
    if value.chars().count()>max{Err(corrupt(format!("{room}'s {key} has the wrong length")))}else{Ok(())}
}
fn nonempty(raw:&Map<String,Value>,key:&str,max:usize,nullable:bool,what:&str)->Result<(),BoardError>{
    text(raw,key,max,nullable,what)?;
    if raw.get(key).and_then(Value::as_str).unwrap_or_default().is_empty()&&!raw.get(key).is_some_and(Value::is_null){return Err(corrupt(format!("{what}'s {key} is empty")));}
    Ok(())
}
fn int(raw:&Map<String,Value>,key:&str,allow_negative:bool,room:&str)->Result<(),BoardError>{let Some(value)=required(raw,key,room)?.as_i64()else{return Err(corrupt(format!("{room}'s {key} must be an integer")))};if !allow_negative&&value<0{return Err(corrupt(format!("{room}'s {key} is negative")))};Ok(())}
fn bool(raw:&Map<String,Value>,key:&str,room:&str)->Result<(),BoardError>{if required(raw,key,room)?.is_boolean(){Ok(())}else{Err(corrupt(format!("{room}'s {key} must be boolean")))}}
fn arr<'a>(raw:&'a Map<String,Value>,key:&str,room:&str)->Result<&'a Vec<Value>,BoardError>{required(raw,key,room)?.as_array().ok_or_else(||corrupt(format!("{room}'s {key} must be a list")))}
fn strings(raw:&Map<String,Value>,key:&str,max:usize,room:&str)->Result<(),BoardError>{let list=arr(raw,key,room)?;if list.len()>max||list.iter().any(|v|v.as_str().is_none_or(|s|s.is_empty()||s.len()>64)){Err(corrupt(format!("{room}'s {key} is not a bounded string list")))}else{Ok(())}}
fn finite(raw:&Map<String,Value>,key:&str,room:&str)->Result<(),BoardError>{match required(raw,key,room)?{Value::Null=>Ok(()),Value::Number(n)=>if n.as_f64().is_some_and(f64::is_finite){Ok(())}else{Err(corrupt(format!("{room}'s {key} is not an amount")))},_=>Err(corrupt(format!("{room}'s {key} is not an amount")))}}
fn object<'a>(raw:&'a Map<String,Value>,key:&str,room:&'static str)->Result<&'a Map<String,Value>,BoardError>{required(raw,key,room)?.as_object().ok_or_else(||corrupt(format!("{room}'s {key} must be an object")))}
fn unknown(raw:&Map<String,Value>,allowed:&[&str],room:&str)->Result<(),BoardError>{if let Some(key)=raw.keys().find(|key|!allowed.contains(&key.as_str())){Err(corrupt(format!("{room} has an unknown field {key}")))}else{Ok(())}}

fn validate_bot(raw:&Map<String,Value>)->Result<(),BoardError>{
    unknown(raw,&["id","name","harnessId","model","thinkingLevel","instructions","role","accent","permissionMode","dispatcher","preferredBotIds","maxCost","maxInvocations","memoryEnabled","autoAcceptWorklog","tone","revision","createdAt","updatedAt",
        // An agent's delegation half (`AgentDelegation`), flattened into the bot; its types are checked when it parses.
        "route","access","isolation","followCaller","fallbackHarness","maxPerTask","maxConcurrent","maxPerSession","maxDepth","projects"],"a bot")?;
    nonempty(raw,"id",64,false,"a bot")?;nonempty(raw,"name",64,false,"a bot")?;nonempty(raw,"harnessId",64,false,"a bot")?;
    for key in ["model","accent","permissionMode"]{text(raw,key,512,true,"a bot")?;}text(raw,"thinkingLevel",32,true,"a bot")?;
    text(raw,"instructions",8000,true,"a bot")?;text(raw,"role",64,true,"a bot")?;
    for key in ["dispatcher","memoryEnabled","autoAcceptWorklog"]{if raw.get(key).is_some(){bool(raw,key,"a bot")?}}
    strings(raw,"preferredBotIds",8,"a bot")?;
    for key in ["maxCost","maxInvocations"]{if raw.get(key).is_some(){finite(raw,key,"a bot")?}}
    if raw.get("maxInvocations").is_some_and(|value|!value.is_null()){int(raw,"maxInvocations",false,"a bot")?;}
    if raw.get("maxCost").is_some_and(|value|!value.is_null()&&value.as_f64().is_some_and(|v|v<0.0)){return Err(corrupt("a bot's maxCost is negative"));}
    if raw.get("tone").is_some()&&raw.get("tone").and_then(Value::as_str).is_none_or(|t|!matches!(t,"plain"|"warm"|"terse")){return Err(corrupt("a bot has an unknown tone"));}
    for key in ["revision","createdAt"]{int(raw,key,false,"a bot")?;}if raw.contains_key("updatedAt"){int(raw,"updatedAt",false,"a bot")?;}
    if raw.get("revision").and_then(Value::as_i64).is_none_or(|r|r<1){return Err(corrupt("a bot has no revision"));}
    Ok(())
}
fn validate_member(raw:&Map<String,Value>)->Result<(),BoardError>{
    nonempty(raw,"id",64,false,"a member")?;nonempty(raw,"botId",64,false,"a member")?;nonempty(raw,"handle",32,false,"a member")?;
    int(raw,"rank",false,"a member")?;for key in ["canLead","consultable","enabled"]{bool(raw,key,"a member")?;}strings(raw,"consultants",12,"a member")?;
    if raw.get("nativeSession").is_some_and(|value|!value.is_null()){
        let native=object(raw,"nativeSession","a member")?;nonempty(native,"harnessId",64,false,"a native session")?;nonempty(native,"nativeId",512,false,"a native session")?;
    }int(raw,"deliveredSeq",false,"a member")?;int(raw,"sessionRevision",false,"a member")?;Ok(())
}
fn validate_room(raw:&Map<String,Value>)->Result<(),BoardError>{
    unknown(raw,&["id","name","topic","workspaceId","workspaceName","workspacePath","archived","leadMemberId","members","budgets","tombstones","createdAt","updatedAt"],"a room")?;
    nonempty(raw,"id",64,false,"a room")?;nonempty(raw,"name",100,false,"a room")?;text(raw,"topic",500,true,"a room")?;nonempty(raw,"workspaceId",128,false,"a room")?;nonempty(raw,"workspacePath",4096,false,"a room")?;
    for key in ["archived"]{bool(raw,key,"a room")?;}text(raw,"leadMemberId",64,true,"a room")?;
    let members=arr(raw,"members","a room")?;if members.len()>12{return Err(corrupt("too many room members"));}
    for member in members {let member=member.as_object().ok_or_else(||corrupt("a member is not an object"))?;validate_member(member)?;}
    let budgets=object(raw,"budgets","a room")?;
    for key in ["maxDirectResponders","maxConsultRequests","maxInvocations","maxInvocationsPerMember","turnWallClockMs","queueMax"]{int(budgets,key,false,"a room budget")?;}
    finite(budgets,"maxCost","a room budget")?;
    for tombstone in raw.get("tombstones").and_then(Value::as_array).into_iter().flatten(){let tombstone=tombstone.as_object().ok_or_else(||corrupt("a tombstone is not an object"))?;text(tombstone,"harnessId",64,false,"a tombstone")?;text(tombstone,"nativeId",512,false,"a tombstone")?;}
    for key in ["createdAt","updatedAt"]{int(raw,key,false,"a room")?;}Ok(())
}
fn validate_record(raw:&Map<String,Value>)->Result<(),BoardError>{
    let kind=raw.get("kind").and_then(Value::as_str).unwrap_or("");
    if !matches!(kind,"user"|"bot_run"|"consultation"|"notice"){return Err(corrupt("a record has an unknown kind"));}
    unknown(raw,&["kind","id","seq","at","turnId","text","mentions","memberId","invocationId","consultOf","status","model","thinkingLevel","items","usage","latencyMs","error","fromMemberId","toMemberId","question","outcome","reason","level","action"],"a record")?;
    text(raw,"id",64,false,"a record")?;int(raw,"seq",false,"a record")?;int(raw,"at",false,"a record")?;text(raw,"turnId",64,kind=="notice","a record")?;
    match kind {
        "user"=>{text(raw,"text",100_000,false,"a user record")?;strings(raw,"mentions",12,"a user record")?},
        "bot_run"=>{text(raw,"memberId",64,false,"a run")?;text(raw,"invocationId",64,false,"a run")?;text(raw,"status",16,false,"a run")?;text(raw,"model",512,true,"a run")?;if raw.get("latencyMs").is_some_and(|value|!value.is_null()){int(raw,"latencyMs",false,"a run")?;}if raw.contains_key("error"){text(raw,"error",65536,true,"a run")?;}
            if !matches!(raw.get("status").and_then(Value::as_str),Some("running"|"done"|"failed"|"stopped")){return Err(corrupt("a run state is invalid"));}
            let items=arr(raw,"items","a run")?;if items.iter().any(|item|item.get("kind").and_then(Value::as_str).is_none()||item.get("id").and_then(Value::as_str).is_none()){return Err(corrupt("a run's item has no id or kind"));}
        },
        "consultation"=>{for key in ["fromMemberId","toMemberId"]{text(raw,key,64,false,"a consultation")?;}text(raw,"question",4000,false,"a consultation")?;if !matches!(raw.get("outcome").and_then(Value::as_str),Some("requested"|"refused"|"answered"|"failed")){return Err(corrupt("a consultation's outcome is invalid"));}},
        _=>{text(raw,"text",100_000,false,"a notice")?;if !matches!(raw.get("level").and_then(Value::as_str),Some("info"|"warning"|"error")){return Err(corrupt("a notice's level is invalid"));}}
    }Ok(())
}
fn read_json(file:&Path)->Result<Option<Value>,BoardError>{
    match fs::read_to_string(file){
        Err(error)if error.kind()==std::io::ErrorKind::NotFound=>Ok(None),
        Err(error)=>Err(read_error(error)),
        Ok(text)=>serde_json::from_str(&text).map(Some).map_err(|_|corrupt(format!("{} is not JSON",file.file_name().unwrap_or_default().to_string_lossy()))),
    }
}
fn parse_model<T:serde::de::DeserializeOwned>(raw:Value,room:&str)->Result<T,BoardError>{serde_json::from_value(raw).map_err(|error|corrupt(format!("{room}: {error}")))}
impl BoardStore {
    pub fn new(dir:PathBuf)->Self{Self{dir}}
    fn bots_file(&self)->PathBuf{self.dir.join("bots.json")}
    fn rooms_file(&self)->PathBuf{self.dir.join("rooms.json")}
    fn schema_file(&self)->PathBuf{self.dir.join("schema.json")}
    fn room_dir(&self,id:&str)->Result<PathBuf,BoardError>{if !valid_id(id){return Err(corrupt("an invalid room id"));}Ok(self.dir.join("rooms").join(id))}
    fn config_file(&self,id:&str)->Result<PathBuf,BoardError>{Ok(self.room_dir(id)?.join("config.json"))}
    fn records_file(&self,id:&str)->Result<PathBuf,BoardError>{Ok(self.room_dir(id)?.join("records.jsonl"))}
    fn runtime_file(&self,id:&str)->Result<PathBuf,BoardError>{Ok(self.room_dir(id)?.join("runtime.json"))}
    pub fn load(&self)->Result<Contents,BoardError>{
        let Some(schema)=read_json(&self.schema_file())?else{
            let bots=read_json(&self.bots_file())?;let rooms=read_json(&self.rooms_file())?;let stray=fs::read_dir(self.dir.join("rooms")).ok();
            if bots.is_some()||rooms.is_some()||stray.is_some_and(|mut dir|dir.next().is_some()){return Err(corrupt("schema.json is missing but Board state exists"));}
            return Ok(Contents::default());
        };
        let schema=schema.as_object().ok_or_else(||corrupt("schema.json is not an object"))?;
        if schema.get("version").and_then(Value::as_u64)!=Some(u64::from(BOARD_STORE_VERSION)){return Err(corrupt("its schema is not the one this server reads"));}
        let bots=match read_json(&self.bots_file())?{None=>Vec::new(),Some(raw)=>{
            let list=raw.as_object().and_then(|raw|raw.get("bots")).and_then(Value::as_array).ok_or_else(||corrupt("bots.json is not a bot list"))?;
            if list.len()>100{return Err(corrupt("too many bots"));}
            let mut bots=Vec::with_capacity(list.len());for bot in list {let object=bot.as_object().ok_or_else(||corrupt("a bot is not an object"))?;validate_bot(object)?;bots.push(parse_model(bot.clone(),"a bot")?);}bots
        }};
        if let Some(index)=read_json(&self.rooms_file())?{let _=index;}else if fs::read_dir(self.dir.join("rooms")).ok().is_some_and(|mut rows|rows.next().is_some()){return Err(corrupt("rooms.json is missing but room folders exist"));}
        let mut contents=Contents{bots,..Default::default()};
        if let Some(index)=read_json(&self.rooms_file())?{
            let entries=index.as_object().and_then(|raw|raw.get("rooms")).and_then(Value::as_array).ok_or_else(||corrupt("rooms.json is not a room index"))?;
            if entries.len()>50{return Err(corrupt("too many rooms"));}
            let mut ids=Vec::new();
            for entry in entries {let entry=entry.as_object().ok_or_else(||corrupt("an index row is not an object"))?;text(entry,"id",64,false,"a room index")?;let id=entry.get("id").and_then(Value::as_str).unwrap_or_default().to_string();let config=read_json(&self.config_file(&id)?)?.ok_or_else(||corrupt(format!("room {id} has no config.json")))?;
                let object=config.as_object().ok_or_else(||corrupt("a room config is not an object"))?;validate_room(object)?;let room:RoomRecord=parse_model(config,"a room config")?;if room.id!=id{return Err(corrupt("a room index and its config disagree"));}ids.push(id.clone());contents.rooms.push(room);
                if let Some(runtime)=read_json(&self.runtime_file(&id)?)? {validate_runtime(&runtime)?;contents.runtimes.insert(id,runtime);}
            }
            if let Ok(entries)=fs::read_dir(self.dir.join("rooms")){for entry in entries {let entry=entry.map_err(read_error)?;if entry.file_type().map_err(read_error)?.is_dir()&&!ids.contains(&entry.file_name().to_string_lossy().into_owned()){return Err(corrupt(format!("room folder {} is not in rooms.json",entry.file_name().to_string_lossy())));}}}
        }
        Ok(contents)
    }
    fn ensure_schema(&self)->Result<(),BoardError>{
        make_private_dir(&self.dir)?;
        if !self.schema_file().exists(){atomic_write(&self.schema_file(),&pretty(json!({"version":BOARD_STORE_VERSION})))?;}Ok(())
    }
    /// The older stores already folded into agents (`agents.rs`): kept beside bots.json, read on every role lookup.
    pub fn read_imported(&self)->Result<std::collections::BTreeSet<String>,BoardError>{Ok(read_json(&self.dir.join("agents-imported.json"))?.and_then(|value|serde_json::from_value::<Vec<String>>(value["keys"].clone()).ok()).unwrap_or_default().into_iter().collect())}
    pub fn save_imported(&self,keys:&std::collections::BTreeSet<String>)->Result<(),BoardError>{self.ensure_schema()?;atomic_write(&self.dir.join("agents-imported.json"),&pretty(json!({"keys":keys})))}
    /// Each bot's earlier versions, newest first (`bot-history.json`); an entry that does not parse is dropped.
    pub fn read_history(&self)->Result<std::collections::BTreeMap<String,Vec<BotRecord>>,BoardError>{
        let raw=read_json(&self.dir.join("bot-history.json"))?;
        Ok(raw.as_ref().and_then(|raw|raw.get("bots")).and_then(Value::as_object).map(|bots|bots.iter().map(|(id,list)|(id.clone(),list.as_array().into_iter().flatten().filter_map(|entry|serde_json::from_value::<BotRecord>(entry.clone()).ok()).collect())).collect()).unwrap_or_default())
    }
    pub fn save_history(&self,history:&std::collections::BTreeMap<String,Vec<BotRecord>>)->Result<(),BoardError>{self.ensure_schema()?;atomic_write(&self.dir.join("bot-history.json"),&pretty(json!({"bots":history})))}
    pub fn save_bots(&self,bots:&[BotRecord])->Result<(),BoardError>{self.ensure_schema()?;atomic_write(&self.bots_file(),&pretty(json!({"bots":bots}))) }
    pub fn save_rooms_index(&self,rooms:&[RoomRecord])->Result<(),BoardError>{self.ensure_schema()?;let rows=rooms.iter().map(|room|json!({"id":room.id,"name":room.name,"archived":room.archived,"updatedAt":room.updated_at})).collect::<Vec<_>>();atomic_write(&self.rooms_file(),&pretty(json!({"rooms":rows}))) }
    pub fn save_room_config(&self,room:&RoomRecord)->Result<(),BoardError>{self.ensure_schema()?;let object=serde_json::to_value(room).unwrap_or(Value::Null);atomic_write(&self.config_file(&room.id)?,&pretty(object))}
    pub fn append_records(&self,id:&str,records:&[Value])->Result<(),BoardError>{
        if records.is_empty(){return Ok(());}self.ensure_schema()?;
        for record in records {if let Some(raw)=record.as_object(){validate_record(raw)?;}else{return Err(corrupt("a record is not an object"));}}
        let file=self.records_file(id)?;if let Some(dir)=file.parent(){make_private_dir(dir)?;}
        let mut line=String::new();for record in records {line.push_str(&serde_json::to_string(record).map_err(|error|write_error(Error::other(error)))?);line.push('\n');}
        let mut options=fs::OpenOptions::new();options.append(true).create(true);
        #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
        let mut handle=options.open(file).map_err(write_error)?;handle.write_all(line.as_bytes()).map_err(write_error)?;handle.sync_all().map_err(write_error)
    }
    pub fn read_records(&self,id:&str,before:Option<i64>,limit:usize)->Result<Vec<Value>,BoardError>{
        let file=self.records_file(id)?;
        let text=match fs::read_to_string(&file){Ok(text)=>text,Err(error)if error.kind()==std::io::ErrorKind::NotFound=>return Ok(Vec::new()),Err(error)=>return Err(read_error(error))};
        if text.is_empty(){return Ok(Vec::new());}
        let truncated=!text.ends_with('\n');let mut lines=text.lines().collect::<Vec<_>>();if truncated{lines.pop();}
        let mut records=Vec::new();
        for (at,line) in lines.into_iter().enumerate() {let raw:Value=serde_json::from_str(line).map_err(|_|corrupt(format!("records.jsonl line {} is not JSON",at+1)))?;let raw=raw.as_object().ok_or_else(||corrupt("a record is not an object"))?;validate_record(raw)?;records.push(serde_json::from_str::<Value>(line).unwrap_or(Value::Null));}
        if let Some(before)=before{records.retain(|record|record.get("seq").and_then(Value::as_i64).is_some_and(|seq|seq<before));}
        let at=records.len().saturating_sub(limit.max(1));Ok(records[at..].to_vec())
    }
    pub fn save_runtime(&self,id:&str,runtime:&StoredRuntime)->Result<(),BoardError>{self.ensure_schema()?;validate_runtime(runtime)?;atomic_write(&self.runtime_file(id)?,&pretty(runtime.clone())) }
    pub fn read_runtime(&self,id:&str)->Result<Option<StoredRuntime>,BoardError>{
        let value=read_json(&self.runtime_file(id)?)?;
        if let Some(value)=&value{validate_runtime(value)?;}
        Ok(value)
    }
}

fn validate_runtime(raw:&Value)->Result<(),BoardError>{
    let Some(raw)=raw.as_object()else{return Err(corrupt("runtime.json is not an object"))};
    unknown(raw,&["activeTurnId","queue","generation","clientTurns"],"a runtime")?;
    if raw.contains_key("activeTurnId"){text(raw,"activeTurnId",64,true,"a runtime")?;}
    int(raw,"generation",false,"a runtime")?;
    for turn in arr(raw,"queue","a runtime")?{let turn=turn.as_object().ok_or_else(||corrupt("a queued turn is not an object"))?;
        for key in ["id","text"]{text(turn,key,100_000,false,"a queued turn")?;}strings(turn,"mentions",12,"a queued turn")?;int(turn,"queuedAt",false,"a queued turn")?;if turn.contains_key("clientId"){text(turn,"clientId",128,false,"a queued turn")?;}
    }
    for entry in raw.get("clientTurns").and_then(Value::as_array).into_iter().flatten(){let entry=entry.as_object().ok_or_else(||corrupt("a client turn is not an object"))?;text(entry,"clientId",128,false,"a client turn")?;
        let turn=object(entry,"turn","a client turn")?;text(turn,"id",64,false,"a client turn")?;text(turn,"state",32,false,"a client turn")?;}
    Ok(())
}
fn pretty(value:Value)->String{format!("{}\n",serde_json::to_string_pretty(&value).unwrap_or_default())}
fn make_private_dir(dir:&Path)->Result<(),BoardError>{
    fs::create_dir_all(dir).map_err(write_error)?;
    #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;fs::set_permissions(dir,fs::Permissions::from_mode(0o700)).map_err(write_error)?;}
    Ok(())
}
fn atomic_write(file:&Path,text:&str)->Result<(),BoardError>{
    let dir=file.parent().ok_or_else(||write_error(Error::other("a Board path has no parent")))?;
    make_private_dir(dir)?;
    let tmp=file.with_extension(format!("{}.{}.tmp",std::process::id(),awui_harness::chats::uuid_v4()));
    let mut options=fs::OpenOptions::new();options.write(true).create(true).truncate(true);
    #[cfg(unix)] {use std::os::unix::fs::OpenOptionsExt;options.mode(0o600);}
    let result=(|| {let mut handle=options.open(&tmp).map_err(write_error)?;handle.write_all(text.as_bytes()).map_err(write_error)?;handle.sync_all().map_err(write_error)?;fs::rename(&tmp,file).map_err(write_error)})();
    if result.is_err(){let _=fs::remove_file(tmp);}result
}

#[cfg(test)]
mod tests{
    use super::*;
    use super::super::{MemberRecord,NativeSessionRef};
    fn bot()->BotRecord{serde_json::from_value(json!({"id":"bot-1","name":"Atlas","harnessId":"fake","model":null,"thinkingLevel":null,"instructions":"","role":"lead","accent":null,"permissionMode":null,"dispatcher":false,"preferredBotIds":[],"maxCost":null,"maxInvocations":null,"memoryEnabled":true,"autoAcceptWorklog":false,"tone":"plain","revision":1,"createdAt":1,"updatedAt":1})).unwrap()}
    fn room()->RoomRecord{serde_json::from_value(json!({"id":"room_1","name":"Stocks","topic":null,"workspaceId":"ws-1","workspacePath":"/proj","archived":false,"leadMemberId":"m-1","members":[{"id":"m-1","botId":"bot-1","handle":"atlas","rank":0,"canLead":true,"consultable":true,"consultants":[],"enabled":true,"nativeSession":{"harnessId":"fake","nativeId":"native-1"},"deliveredSeq":0,"sessionRevision":0}],"budgets":{"maxDirectResponders":4,"maxConsultRequests":4,"maxInvocations":8,"maxInvocationsPerMember":3,"turnWallClockMs":180000,"queueMax":20,"maxCost":null},"tombstones":[{"harnessId":"fake","nativeId":"old-native"}],"createdAt":1,"updatedAt":1})).unwrap()}
    fn record(seq:i64)->Value{json!({"kind":"user","id":format!("u-{seq}"),"seq":seq,"at":seq,"turnId":"t-1","text":format!("message {seq}"),"mentions":[]})}
    fn fixture()->(PathBuf,BoardStore){let dir=std::env::temp_dir().join(format!("awui-wp6-store-{}",awui_harness::chats::uuid_v4()));(dir.clone(),BoardStore::new(dir.join("boards")))}
    #[test]
    fn an_empty_store_writes_nothing_then_round_trips_the_reference_fixture(){
        let (root,store)=fixture();let loaded=store.load().unwrap();assert!(loaded.rooms.is_empty());assert!(!store.schema_file().exists());
        store.save_bots(&[bot()]).unwrap();store.save_room_config(&room()).unwrap();store.save_rooms_index(&[room()]).unwrap();
        store.append_records("room_1",&[record(1),record(2)]).unwrap();
        let runtime=json!({"activeTurnId":"t-2","queue":[{"id":"t-3","text":"queued","mentions":[],"queuedAt":3}],"generation":2,"clientTurns":[{"clientId":"c1","turn":{"id":"t-3","state":"queued","text":"queued","mentions":[],"directMemberIds":[],"queuedAt":3,"startedAt":null,"endedAt":null,"invocationCount":0,"consultCount":0}}]});
        store.save_runtime("room_1",&runtime).unwrap();let loaded=store.load().unwrap();assert_eq!(loaded.bots[0].id,"bot-1");assert_eq!(loaded.rooms[0].id,"room_1");assert_eq!(loaded.runtimes["room_1"],runtime);assert_eq!(store.read_records("room_1",None,10).unwrap(),vec![record(1),record(2)]);let _=fs::remove_dir_all(root);
    }
    #[test]
    fn successful_runs_round_trip_and_large_streams_leave_400_items(){
        let (root,store)=fixture();
        let run=json!({"kind":"bot_run","id":"i-run","seq":1,"at":1,"turnId":"turn","memberId":"m-1","invocationId":"i-run","status":"done","model":"fake/echo","thinkingLevel":null,"items":[],"usage":null,"latencyMs":4});
        store.append_records("room_1",[run.clone()].as_slice()).unwrap();
        assert_eq!(store.read_records("room_1",None,10).unwrap(),vec![run]);
        let items=(0..405).map(|at|json!({"kind":"assistant","id":format!("a{at}"),"text":"text"})).collect::<Vec<_>>();
        let items=super::super::sessions::bound_items(&items,"i-run");assert_eq!(items.len(),400);assert!(items[100]["text"].as_str().unwrap_or("").contains("omitted"));assert_eq!(items.last().unwrap()["id"],"i-run:a404");let _=fs::remove_dir_all(root);
    }
    #[test]
    fn records_page_backwards_and_only_a_truncated_last_line_is_tolerated(){
        let (root,store)=fixture();store.append_records("room_1",&(1..=5).map(record).collect::<Vec<_>>()).unwrap();
        assert_eq!(store.read_records("room_1",Some(4),2).unwrap().iter().map(|row|row["seq"].as_i64()).collect::<Vec<_>>(),vec![Some(2),Some(3)]);
        fs::write(store.records_file("room_1").unwrap(),format!("{}\n{{\"kind\":\"user\"",serde_json::to_string(&record(1)).unwrap())).unwrap();assert_eq!(store.read_records("room_1",None,10).unwrap().len(),1);
        fs::write(store.records_file("room_1").unwrap(),"{\"kind\":\"user\"}\n").unwrap();assert_eq!(store.read_records("room_1",None,10).unwrap_err().code,"board_store_corrupt");let _=fs::remove_dir_all(root);
    }
    #[test]
    fn malformed_state_is_never_silently_replaced(){
        let (root,store)=fixture();fs::create_dir_all(&store.dir).unwrap();fs::write(store.schema_file(),"{\"version\":2}").unwrap();assert_eq!(store.load().unwrap_err().code,"board_store_corrupt");
        let (root2,other)=fixture();fs::create_dir_all(other.dir.join("rooms/stray")).unwrap();fs::write(other.schema_file(),"{\"version\":1}").unwrap();assert_eq!(other.load().unwrap_err().code,"board_store_corrupt");let _=(fs::remove_dir_all(root),fs::remove_dir_all(root2));
    }
    #[test]
    fn file_permissions_stay_private_on_unix(){
        let (root,store)=fixture();store.save_bots(&[bot()]).unwrap();store.append_records("room_1",&[record(1)]).unwrap();
        #[cfg(unix)]{use std::os::unix::fs::PermissionsExt;assert_eq!(fs::metadata(store.bots_file()).unwrap().permissions().mode()&0o777,0o600);assert_eq!(fs::metadata(store.dir.join("rooms/room_1")).unwrap().permissions().mode()&0o777,0o700);}let _=fs::remove_dir_all(root);
    }
    #[allow(dead_code)] fn _fixture_types(_:MemberRecord,_:NativeSessionRef){}
}
