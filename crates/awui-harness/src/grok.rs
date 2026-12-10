//! Grok's private native transcript store: summary metadata and `updates.jsonl`, read only.
//! Native sessions, not generic ACP `session/list`, are canon. No live child is started here.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use serde_json::Value;
use crate::grok_transcript::{self, GrokFold};
use crate::types::{HarnessUsage, SessionRow};

const MAX_SESSION: u64 = 8 * 1024 * 1024;
const HEAD: u64 = 64 * 1024;
const MAX_SUMMARY: u64 = 64 * 1024;
fn realpath(path: &Path) -> PathBuf { std::fs::canonicalize(path).unwrap_or_else(|_|path.to_path_buf()) }

#[derive(Clone)]
pub struct GrokStore { root:PathBuf }
impl GrokStore {
    pub fn new(root:PathBuf) -> Self { Self { root } }
    fn groups(&self,cwd:&Path) -> Vec<PathBuf> {
        let session_root=self.root.join("sessions");
        let mut groups=vec![session_root.join(grok_transcript::encoded_cwd(cwd))];
        for entry in session_root.read_dir().into_iter().flatten().flatten().filter(|entry|entry.file_type().is_ok_and(|kind|kind.is_dir())) {
            let cwd_file=entry.path().join(".cwd");
            let Ok(meta)=std::fs::metadata(&cwd_file) else{continue};
            if meta.len()>64*1024{continue}
            let marker=std::fs::read_to_string(cwd_file).unwrap_or_default();
            if realpath(Path::new(marker.trim()))==realpath(cwd) && !groups.contains(&entry.path()) {groups.push(entry.path());}
        }
        groups
    }
    fn find(&self,cwd:&Path,native_id:&str) -> Option<PathBuf> {
        if !grok_transcript::is_session_id(native_id){return None}
        let path=self.groups(cwd).into_iter().map(|group|group.join(native_id)).find(|path|std::fs::metadata(path).is_ok_and(|meta|meta.is_dir()))?;
        let meta=read_summary(&path)?;
        if realpath(Path::new(&meta.summary.cwd))!=realpath(cwd){return None}
        Some(path)
    }
    /// Head-and-tail, skipping the two cut edges. No half-written final line becomes a record.
    fn text(file:&Path) -> Option<String> {
        let size=std::fs::metadata(file).ok()?.len();
        let mut handle=std::fs::File::open(file).ok()?;
        let read_at=|offset:u64,length:u64,mut handle:std::fs::File|->Option<String>{
            handle.seek(SeekFrom::Start(offset)).ok()?;let mut bytes=Vec::new();handle.take(length).read_to_end(&mut bytes).ok()?;Some(String::from_utf8_lossy(&bytes).into_owned())
        };
        if size<=MAX_SESSION{return read_at(0,size,handle)}
        let half=MAX_SESSION/2;let head=read_at(0,half,handle.try_clone().ok()?)?;let tail=read_at(size-half,half,handle)?;
        Some(format!("{}{}",head[..head.rfind('\n').map_or(0,|at|at+1)].to_string(),tail[tail.find('\n').map_or(0,|at|at+1)..].to_string()))
    }
    fn read(&self,cwd:&Path,native_id:&str) -> Option<(grok_transcript::Summary,Vec<GrokFold>)> {
        let dir=self.find(cwd,native_id)?;
        let summary=read_summary(&dir)?.summary;
        let text=Self::text(&dir.join("updates.jsonl"))?;
        Some((summary,grok_transcript::folds_from_jsonl(&text)))
    }
    pub fn transcript(&self,cwd:&Path,native_id:&str) -> Option<(Option<String>,Vec<Value>)> {
        let (meta,folds)=self.read(cwd,native_id)?;
        Some((meta.generated_title,grok_transcript::items_from_folds(&folds)))
    }
    pub fn usage_entries(&self,cwd:&Path,native_id:&str) -> Option<Vec<Value>> {
        self.read(cwd,native_id).map(|(_,folds)|grok_transcript::usage_from_folds(&folds).1)
    }
    pub fn usage(&self,cwd:&Path,native_id:&str) -> Option<HarnessUsage> {
        self.read(cwd,native_id).map(|(_,folds)|grok_transcript::usage_from_folds(&folds).0)
    }
    /// Only the owned native session supplies its standard resumption command.
    pub fn resume_command(&self,cwd:&Path,native_id:&str) -> Option<Vec<String>> { self.find(cwd,native_id).map(|_|vec!["grok".into(),"--resume".into(),native_id.into()]) }
    pub fn recent(&self,limit:usize) -> Vec<SessionRow> {
        let mut candidates=Vec::new();
        for group in self.root.join("sessions").read_dir().into_iter().flatten().flatten().filter(|entry|entry.file_type().is_ok_and(|kind|kind.is_dir())) {
            for session in group.path().read_dir().into_iter().flatten().flatten().filter(|entry|entry.file_type().is_ok_and(|kind|kind.is_dir())) {
                let id=session.file_name().to_string_lossy().to_string();
                if !grok_transcript::is_session_id(&id){continue}
                let file=session.path().join("summary.json");let Ok(stat)=std::fs::metadata(file)else{continue};
                let Some(mtime)=stat.modified().ok().and_then(|time|time.duration_since(std::time::UNIX_EPOCH).ok()).map(|duration|duration.as_millis() as i64)else{continue};
                candidates.push((mtime,session.path()));
            }
        }
        candidates.sort_by_key(|(mtime,_)|std::cmp::Reverse(*mtime));
        candidates.into_iter().filter_map(|(mtime,dir)|read_summary(&dir).map(|meta|(meta,mtime))).filter_map(|(meta,mtime)|{
            let title=meta.summary.generated_title.clone().or(meta.prompt).unwrap_or_else(||"New chat".into());
            Some(SessionRow {native_id:meta.summary.id,cwd:Some(meta.summary.cwd),updated_at:Some(mtime),title})
        }).take(limit).collect()
    }
    /// The small parent-side record proves the child belongs to this session, not merely this project.
    pub fn subagent_transcript(&self,cwd:&Path,parent:&str,child:&str) -> Option<Vec<Value>> {
        if !grok_transcript::is_session_id(parent)||!grok_transcript::is_session_id(child){return None}
        let dir=self.find(cwd,parent)?;
        let file=dir.join("subagents").join(child).join("meta.json");
        if !std::fs::metadata(&file).is_ok_and(|meta|meta.is_file()&&meta.len()<=MAX_SUMMARY){return None}
        let meta:Value=serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        if meta.get("parent_session_id").and_then(Value::as_str)!=Some(parent)||meta.get("child_session_id").and_then(Value::as_str)!=Some(child){return None}
        self.transcript(cwd,child).map(|(_,items)|items)
    }
}
struct Meta { summary:grok_transcript::Summary, prompt:Option<String> }
fn read_summary(dir:&Path) -> Option<Meta> {
    let file=dir.join("summary.json");let stat=std::fs::metadata(&file).ok()?;
    if !stat.is_file()||stat.len()>MAX_SUMMARY{return None}
    let summary=grok_transcript::parse_summary(&serde_json::from_slice::<Value>(&std::fs::read(&file).ok()?).ok()?)?;
    if summary.id != dir.file_name()?.to_string_lossy(){return None}
    let prompt=(summary.generated_title.is_none()).then(||{
        let file=dir.join("updates.jsonl");let mut handle=std::fs::File::open(file).ok()?;let mut bytes=Vec::new();handle.take(HEAD).read_to_end(&mut bytes).ok()?;grok_transcript::first_prompt(&String::from_utf8_lossy(&bytes))
    }).flatten();
    Some(Meta{summary,prompt})
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const ID:&str="55555555-5555-4555-8555-555555555555";
    fn plant(dir:&Path,cwd:&Path,id:&str,updates:&[Value],title:Option<&str>){
        let target=dir.join("sessions").join(grok_transcript::encoded_cwd(cwd)).join(id);
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("summary.json"),serde_json::to_vec_pretty(&json!({"info":{"id":id,"cwd":cwd.to_string_lossy()},"generated_title":title,"created_at":"2026-12-05T00:00:00Z","updated_at":"2026-12-05T10:00:00Z","num_messages":updates.len()})).unwrap()).unwrap();
        let text=updates.iter().map(|update|json!({"timestamp":1792245548,"method":"session/update","params":{"update":update}}).to_string()).collect::<Vec<_>>().join("\n");
        std::fs::write(target.join("updates.jsonl"),if text.is_empty(){String::new()}else{format!("{text}\n")}).unwrap();
    }
    #[test]fn native_transcripts_are_confined_to_their_project(){
        let scratch=crate::testing::Scratch::new("grok-native");let project=scratch.path.join("project");std::fs::create_dir_all(&project).unwrap();
        plant(&scratch.path.clone(),&project,ID,&[json!({"sessionUpdate":"user_message_chunk","content":[{"type":"text","text":"hi"}]}),json!({"sessionUpdate":"agent_message_chunk","content":[{"type":"text","text":"hello"}]}),json!({"sessionUpdate":"turn_completed","usage":{"inputTokens":10,"outputTokens":12,"cachedReadTokens":100,"cacheCreationTokens":2,"costUsdTicks":100000000}})],None);
        let store=GrokStore::new(scratch.path.clone());
        assert_eq!(store.transcript(&project,ID).unwrap().1.iter().map(|item|item["kind"].as_str().unwrap()).collect::<Vec<_>>(),["user","assistant"]);
        assert_eq!(store.usage(&project,ID).unwrap().cost,Some(0.01));
        assert_eq!(store.recent(10)[0].title,"hi");
        assert!(store.transcript(&scratch.path,ID).is_none());
        assert!(store.transcript(&project,"../../etc/passwd").is_none());
        assert_eq!(store.resume_command(&project,ID).unwrap(),["grok","--resume",ID]);
        let previous=store.transcript(&project,ID).unwrap().1.len();
        plant(&scratch.path.clone(),&project,ID,&[json!({"sessionUpdate":"user_message_chunk","content":[{"type":"text","text":"hi"}]})],Some("Named session"));
        assert_eq!(store.transcript(&project,ID).unwrap().0.as_deref(),Some("Named session"));
        assert!(previous>0,"the fixture is not rewritten by GrokStore");
    }
    #[test]fn a_sibling_cwd_marker_and_parent_owned_subagent_are_read(){
        let scratch=crate::testing::Scratch::new("grok-children");let project=scratch.path.join("project");std::fs::create_dir_all(&project).unwrap();
        let group="a-very-long-slug-and-hash";
        std::fs::create_dir_all(scratch.path.join("sessions").join(group)).unwrap();
        std::fs::write(scratch.path.join("sessions").join(group).join(".cwd"),format!("{}\n",project.to_string_lossy())).unwrap();
        let dir=scratch.path.join("sessions").join(group).join(ID);std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("summary.json"),json!({"info":{"id":ID,"cwd":project.to_string_lossy()},"generated_title":null}).to_string()).unwrap();
        std::fs::write(dir.join("updates.jsonl"),json!({"timestamp":1792245548,"method":"session/update","params":{"update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"hello"}}}}).to_string()+"\n").unwrap();
        let other="33333333-3333-4333-8333-333333333333";
        std::fs::create_dir_all(scratch.path.join("other-project")).unwrap();
        plant(&scratch.path.clone(),&scratch.path.join("other-project"),other,&[],None);
        let store=GrokStore::new(scratch.path.clone());
        assert_eq!(store.recent(10).len(),2);
        assert_eq!(store.transcript(&project,ID).unwrap().1.len(),1);
        assert!(store.transcript(&project,other).is_none());
        let child="11111111-1111-4111-8111-111111111111";
        std::fs::create_dir_all(dir.join("subagents").join(child)).unwrap();
        std::fs::write(dir.join("subagents").join(child).join("meta.json"),json!({"parent_session_id":ID,"child_session_id":child}).to_string()).unwrap();
        let child_dir=scratch.path.join("sessions").join(grok_transcript::encoded_cwd(&project)).join(child);std::fs::create_dir_all(&child_dir).unwrap();
        std::fs::write(child_dir.join("summary.json"),json!({"info":{"id":child,"cwd":project.to_string_lossy()}}).to_string()).unwrap();
        std::fs::write(child_dir.join("updates.jsonl"),json!({"timestamp":1792245548,"method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"pong"}}}}).to_string()).unwrap();
        assert_eq!(store.subagent_transcript(&project,ID,child).unwrap()[0]["text"],"pong");
        assert!(store.subagent_transcript(&project,other,child).is_none());
        assert!(store.subagent_transcript(&project,ID,"33333333-3333-4333-8333-333333333333").is_none());
    }
}
