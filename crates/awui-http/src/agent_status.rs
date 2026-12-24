// The agent's one-line status per native session, kept in awui's state folder.
// Stored comments are one bounded line and at most 200 characters, as the TS store's are.
use std::{collections::{HashMap, VecDeque}, path::{Path, PathBuf}, sync::{Arc, Mutex}};
use serde_json::{Value, json};
const MAX_ENTRIES: usize=500;
const MAX_COMMENT_CHARS: usize=200;

#[derive(Default)]
pub struct AgentStatuses { lines:Mutex<(HashMap<String,Value>,VecDeque<String>)>, file:Option<PathBuf>, write:Mutex<()>, on_change:Mutex<Option<Arc<dyn Fn()+Send+Sync>>> }
impl std::fmt::Debug for AgentStatuses { fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.debug_struct("AgentStatuses").field("file",&self.file).finish() } }
impl AgentStatuses {
    pub fn open(dir:&Path)->Self {
        let file=dir.join("agent-status.json");let mut lines=HashMap::new();let mut order=VecDeque::new();
        if let Ok(text)=std::fs::read_to_string(&file)
            && let Ok(Value::Object(rows))=serde_json::from_str::<Value>(&text)
        {
            for(session,line)in rows {
                if let Some(valid)=cleaned(&line) {lines.insert(session.clone(),valid);order.push_back(session);}
            }
        }
        Self{lines:Mutex::new((lines,order)),file:Some(file),write:Mutex::new(()),on_change:Mutex::new(None)}
    }
    /// Told after any stored line changes, so the session-list cache drops its copy.
    pub fn set_on_change(&self,hook:Arc<dyn Fn()+Send+Sync>){if let Ok(mut current)=self.on_change.lock(){*current=Some(hook);}}
    fn changed(&self){let hook=self.on_change.lock().ok().and_then(|hook|hook.clone());if let Some(hook)=hook{hook();}}
    pub fn get(&self,session:&str)->Option<Value>{self.lines.lock().ok()?.0.get(session).cloned()}
    /// Set one line and persist it. An unchanged line makes no file write.
    pub fn set(&self,session:&str,line:Value){
        if !self.put(session,&line) {return}
        self.persist();
        self.changed();
    }
    /// Update many lines in memory and say whether any value changed, so a read path can
    /// write the file once instead of once per row. Unchanged values do not mark it dirty.
    pub fn update_many(&self,lines:&HashMap<String,Value>)->bool{
        let mut dirty=false;
        for(session,line)in lines { dirty |= self.put(session,line); }
        dirty
    }
    /// Insert one normalized line into memory; true when its stored value changed.
    fn put(&self,session:&str,line:&Value)->bool{
        let Some(line)=cleaned(line) else{return false};
        let Ok(mut state)=self.lines.lock() else{return false};
        let (lines,order)=&mut *state;
        let changed=lines.get(session)!=Some(&line);
        lines.insert(session.to_string(),line);
        order.retain(|id|id!=session);
        order.push_back(session.to_string());
        while order.len()>MAX_ENTRIES {
            if let Some(oldest)=order.pop_front(){lines.remove(&oldest);}
        }
        changed
    }
    /// Write the whole map atomically: a private temp file, then a rename. The map lock is
    /// released before the file I/O; the write lock keeps concurrent snapshots in order.
    pub fn persist(&self){
        let Some(file)=&self.file else{return};
        // Only a file write; callers that reach it from a read path invalidate separately.
        let Ok(_writing)=self.write.lock() else{return};
        let Ok(state)=self.lines.lock() else{return};
        let mut rows=serde_json::Map::new();for(session,line)in &state.0{rows.insert(session.clone(),line.clone());}
        drop(state);
        let Ok(text)=serde_json::to_string(&Value::Object(rows))else{return};
        if let Some(parent)=file.parent(){let _=std::fs::create_dir_all(parent);}
        let tmp=file.with_extension(format!("{}.tmp",rand::random::<u64>()));
        #[cfg(unix)]let result={
            use std::{io::Write,os::unix::fs::OpenOptionsExt};
            std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut out|out.write_all(text.as_bytes()))
        };
        #[cfg(not(unix))]let result=std::fs::write(&tmp,text);
        if result.is_ok(){let _=std::fs::rename(&tmp,file);}else{let _=std::fs::remove_file(&tmp);}
    }
}
fn valid(line:&Value)->Option<Value>{
    let state=line.get("state")?.as_str().filter(|state|matches!(*state,"working"|"blocked"|"review"|"done"))?;
    Some(json!({"state":state,"comment":line.get("comment")?.as_str()?,"at":line.get("at")?.as_i64()?}))
}
fn cleaned(line:&Value)->Option<Value>{
    let mut line=valid(line)?;
    let comment=line["comment"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    line["comment"]=if comment.chars().count()>MAX_COMMENT_CHARS {
        json!(format!("{}…",comment.chars().take(MAX_COMMENT_CHARS-1).collect::<String>().trim_end()))
    } else {json!(comment)};
    Some(line)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn status_text_is_bounded_and_cleaned(){let store=AgentStatuses::default();store.set("fake:one",json!({"state":"review","comment":format!("{} ","x".repeat(250)),"at":1}));let stored=store.get("fake:one").unwrap();assert_eq!(stored["comment"].as_str().unwrap().chars().count(),200);assert!(stored["comment"].as_str().unwrap().ends_with('…'));}
    #[test]
    fn an_unchanged_status_does_not_rewrite_the_file(){
        let directory=std::env::temp_dir().join(format!("awui-agent-status-{}-{}",std::process::id(),rand::random::<u64>()));
        std::fs::create_dir_all(&directory).unwrap();
        let store=AgentStatuses::open(&directory);
        let line=json!({"state":"working","comment":"Building","at":7});
        store.set("fake:one",line.clone());
        let file=directory.join("agent-status.json");
        let first=std::fs::metadata(&file).unwrap();
        let bytes=std::fs::read(&file).unwrap();
        #[cfg(unix)]let inode_first={use std::os::unix::fs::MetadataExt;first.ino()};
        store.set("fake:one",line.clone());
        let second=std::fs::metadata(&file).unwrap();
        #[cfg(unix)]{use std::os::unix::fs::MetadataExt;assert_eq!(inode_first,second.ino(),"an unchanged line must not rewrite the file");}
        assert_eq!(second.modified().ok(),first.modified().ok());
        assert_eq!(std::fs::read(&file).unwrap(),bytes);
        // Several changed rows in one call report dirty once; no row reports dirty when unchanged.
        let mut many=HashMap::new();
        many.insert("fake:one".to_string(),line.clone());
        assert!(!store.update_many(&many));
        many.insert("fake:two".to_string(),json!({"state":"review","comment":"Ready","at":8}));
        assert!(store.update_many(&many));
        store.persist();
        let saved:Value=serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved["fake:two"]["state"],"review");
        let _=std::fs::remove_dir_all(&directory);
    }
}
