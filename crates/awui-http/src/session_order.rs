// Per-project/harness session order, shared by every device and server process.
// At most 500 ids per key and 300 projects. Files use a private temp write + rename.
use std::{collections::HashMap, path::{Path, PathBuf}, sync::{Arc, Mutex}};
use serde_json::{Map, Value};

pub struct SessionOrders { rows:Mutex<HashMap<String,Vec<String>>>, file:Option<PathBuf>, on_change:Mutex<Option<Arc<dyn Fn()+Send+Sync>>> }
impl std::fmt::Debug for SessionOrders { fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.debug_struct("SessionOrders").field("file",&self.file).finish() } }
impl SessionOrders {
    pub fn set_on_change(&self,hook:Arc<dyn Fn()+Send+Sync>){if let Ok(mut current)=self.on_change.lock(){*current=Some(hook);}}
    pub fn open(dir:&Path)->Self {
        let file=dir.join("session-order.json");
        let mut rows=HashMap::new();
        if let Ok(text)=std::fs::read_to_string(&file)
            && let Ok(Value::Object(saved))=serde_json::from_str::<Value>(&text)
        {
            for(key,value)in saved {
                if let Some(ids)=clean_ids(&value).filter(|ids|!ids.is_empty()){rows.insert(key,ids);}
            }
        }
        Self{rows:Mutex::new(rows),file:Some(file),on_change:Mutex::new(None)}
    }
    pub fn all(&self)->Value {
        let mut rows=Map::new();
        if let Ok(saved)=self.rows.lock() {
            for(key,ids)in saved.iter(){rows.insert(key.clone(),json!(ids));}
        }
        Value::Object(rows)
    }
    pub fn set(&self,harness:&str,workspace:&str,ids:&[String]){
        let key=format!("{harness}:{workspace}");
        if let Ok(mut rows)=self.rows.lock() {
            rows.remove(&key);
            if !ids.is_empty(){rows.insert(key,ids.to_vec());}
            while rows.len()>300 {
                let Some(oldest)=rows.keys().next().cloned()else{break};rows.remove(&oldest);
            }
        }
        self.save();
        if let Some(hook)=self.on_change.lock().ok().and_then(|hook|hook.clone()){hook();}
    }
    fn save(&self){
        let Some(file)=&self.file else{return};
        let Ok(text)=serde_json::to_string(&self.all())else{return};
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
fn clean_ids(raw:&Value)->Option<Vec<String>>{
    let mut ids=Vec::new();
    for value in raw.as_array()? {
        if let Some(id)=value.as_str()&&!id.is_empty()&&id.len()<=512&&!ids.iter().any(|seen|seen==id){ids.push(id.to_string());}
    }
    Some(ids.into_iter().take(500).collect())
}
use serde_json::json;
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn written_order_survives_reopening_the_store(){
        let root=std::env::temp_dir().join(format!("awui-session-order-{}",rand::random::<u64>()));let store=SessionOrders::open(&root);
        store.set("fake","workspace",&["fake:second".into(),"fake:first".into()]);
        assert_eq!(store.all()["fake:workspace"],json!(["fake:second","fake:first"]));
        assert_eq!(SessionOrders::open(&root).all()["fake:workspace"],json!(["fake:second","fake:first"]));
        let _=std::fs::remove_dir_all(root);
    }
}
