// The agent's one-line status per native session, kept in awui's state folder.
// Stored comments are one bounded line and at most 200 characters, as the TS store's are.
use std::{collections::{HashMap, VecDeque}, path::{Path, PathBuf}, sync::Mutex};
use serde_json::{Value, json};
const MAX_ENTRIES: usize=500;
const MAX_COMMENT_CHARS: usize=200;

#[derive(Debug,Default)]
pub struct AgentStatuses { lines:Mutex<(HashMap<String,Value>,VecDeque<String>)>, file:Option<PathBuf> }
impl AgentStatuses {
    pub fn open(dir:&Path)->Self {
        let file=dir.join("agent-status.json");let mut lines=HashMap::new();let mut order=VecDeque::new();
        if let Ok(text)=std::fs::read_to_string(&file)
            && let Ok(Value::Object(rows))=serde_json::from_str::<Value>(&text)
        {
            for(session,line)in rows {
                if let Some(valid)=valid(&line) {lines.insert(session.clone(),valid);order.push_back(session);}
            }
        }
        Self{lines:Mutex::new((lines,order)),file:Some(file)}
    }
    pub fn get(&self,session:&str)->Option<Value>{self.lines.lock().ok()?.0.get(session).cloned()}
    pub fn set(&self,session:&str,line:Value){
        let Some(mut line)=valid(&line) else{return};
        let comment=line["comment"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        line["comment"]=if comment.chars().count()>MAX_COMMENT_CHARS {
            json!(format!("{}…",comment.chars().take(MAX_COMMENT_CHARS-1).collect::<String>().trim_end()))
        } else {json!(comment)};
        let Ok(mut state)=self.lines.lock() else{return};
        let (lines,order)=&mut *state;
        lines.insert(session.to_string(),line);
        order.retain(|id|id!=session);
        order.push_back(session.to_string());
        while order.len()>MAX_ENTRIES {
            if let Some(oldest)=order.pop_front(){lines.remove(&oldest);}
        }
        save(self.file.as_deref(),lines);
    }
}
fn valid(line:&Value)->Option<Value>{
    let state=line.get("state")?.as_str().filter(|state|matches!(*state,"working"|"blocked"|"review"|"done"))?;
    Some(json!({"state":state,"comment":line.get("comment")?.as_str()?,"at":line.get("at")?.as_i64()?}))
}
fn save(file:Option<&Path>,lines:&HashMap<String,Value>){
    let Some(file)=file else{return};
    let mut rows=serde_json::Map::new();for(session,line)in lines{rows.insert(session.clone(),line.clone());}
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
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn status_text_is_bounded_and_cleaned(){let store=AgentStatuses::default();store.set("fake:one",json!({"state":"review","comment":format!("{} ","x".repeat(250)),"at":1}));let stored=store.get("fake:one").unwrap();assert_eq!(stored["comment"].as_str().unwrap().chars().count(),200);assert!(stored["comment"].as_str().unwrap().ends_with('…'));}
}
