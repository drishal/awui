// Sessions interrupted by a server stop, recorded here for a later explicit open.
// This store never opens a session or starts a harness: its caller decides that.
// An intent is one use, goes stale after a day, and stays in awui's private state.
use std::collections::HashMap;
use std::path::{Path,PathBuf};
use std::sync::Mutex;

/// A bound on the state file, and on the resumes a later open could request.
pub const MAX_INTENTS:usize=50;
/// Work from yesterday is no longer what this chat was doing.
pub const INTENT_TTL_MS:f64=86_400_000.0;
const MAX_SESSION_ID_LEN:usize=200;

/// A missing setting keeps the default; an invalid file never authorizes an automatic prompt.
pub(crate) fn enabled(config_dir: Option<&Path>) -> bool {
    awui_core::user_config::read_user_config(config_dir)
        .is_ok_and(|read| read.and_then(|read| read.config.auto_resume).unwrap_or(true))
}

#[derive(Debug,Clone)]
struct Intent { at:f64, sequence:u64 }

#[derive(Debug)]
pub struct ResumeIntents {
    file:Option<PathBuf>,
    // Insertion order breaks timestamp ties the same way the TypeScript Map does.
    by_session:Mutex<(HashMap<String,Intent>,Vec<String>,u64)>,
}

impl Default for ResumeIntents {
    fn default()->Self { Self::in_memory() }
}

impl ResumeIntents {
    pub fn in_memory()->Self {
        Self { file:None,by_session:Mutex::new((HashMap::new(),Vec::new(),0)) }
    }

    /// Read interrupted sessions recorded by the previous process; junk is ignored.
    pub fn open(state_dir:&Path)->Self {
        let file=state_dir.join("resume-intents.json");
        let store=Self { file:Some(file.clone()),by_session:Mutex::new((HashMap::new(),Vec::new(),0)) };
        if let Ok(text)=std::fs::read_to_string(&file)
            && let Ok(serde_json::Value::Object(rows))=serde_json::from_str::<serde_json::Value>(&text)
        {
            let Ok(mut held)=store.by_session.lock() else{return store};
            let (by_session,order,next)=&mut *held;
            for(id,row)in rows {
                let Some(at)=row.as_f64() else{continue};
                if valid_id(&id)&&at.is_finite() {
                    order.push(id.clone());
                    by_session.insert(id,Intent { at,sequence:*next });
                    *next+=1;
                }
            }
            trim(by_session,order);
        }
        store
    }

    /// Record interrupted sessions in one write; a repeat changes no timestamp or file.
    pub fn mark_many<S:AsRef<str>>(&self,session_ids:&[S],at:f64) {
        if !at.is_finite(){return}
        let Ok(mut held)=self.by_session.lock() else{return};
        let (by_session,order,next)=&mut *held;
        let mut fresh=0;
        for id in session_ids {
            let id=id.as_ref();
            if fresh==MAX_INTENTS{break}
            if !valid_id(id)||by_session.contains_key(id){continue}
            order.push(id.to_string());
            by_session.insert(id.to_string(),Intent { at,sequence:*next });
            *next+=1;
            fresh+=1;
        }
        if fresh==0{return}
        sweep(by_session,order,at);
        trim(by_session,order);
        persist(self.file.as_deref(),by_session,order);
    }

    /// Remove an intent durably before returning true, so a reopened store cannot take it again.
    pub fn take(&self,session_id:&str,now:f64)->bool {
        let Ok(mut held)=self.by_session.lock() else{return false};
        let (by_session,order,_)=&mut *held;
        sweep(by_session,order,now);
        let taken=by_session.remove(session_id).is_some();
        if !taken{return false}
        persist(self.file.as_deref(),by_session,order);
        true
    }

    /// Disabling auto-resume discards every pending continuation, including across restarts.
    pub(crate) fn clear(&self) {
        let Ok(mut held) = self.by_session.lock() else { return };
        let (by_session, order, _) = &mut *held;
        if by_session.is_empty() { return; }
        by_session.clear();
        order.clear();
        persist(self.file.as_deref(), by_session, order);
    }

    /// The pending sessions, oldest first. Merely listing them starts no work.
    pub fn all(&self,now:f64)->Vec<String> {
        let Ok(mut held)=self.by_session.lock() else{return Vec::new()};
        let (by_session,order,_)=&mut *held;
        sweep(by_session,order,now);
        let mut pending=by_session.iter().map(|(id,intent)|(id.clone(),intent.at,intent.sequence)).collect::<Vec<_>>();
        pending.sort_by(|a,b|a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)));
        pending.into_iter().map(|(id,_,_)|id).collect()
    }
}
/// Record ordinary running sessions at a graceful stop. Selection excludes hidden
/// server workers in app.rs; the store handles the one-use file and day bound.
pub fn record_shutdown(state: &crate::app::AppState, at: f64) {
    if !enabled(state.config().config_dir.as_deref()) {
        state.resume_intents().clear();
        return;
    }
    let ids = crate::app::sessions_to_resume(state.chats().list().iter());
    if !ids.is_empty() { state.resume_intents().mark_many(&ids, at); }
}

fn valid_id(id:&str)->bool { !id.is_empty()&&id.len()<=MAX_SESSION_ID_LEN }

/// Sweep before taking so an expired id returns false without rewriting the file.
fn sweep(by_session:&mut HashMap<String,Intent>,order:&mut Vec<String>,now:f64) {
    if !now.is_finite(){return}
    by_session.retain(|_,intent|now-intent.at<=INTENT_TTL_MS);
    order.retain(|id|by_session.contains_key(id));
}
fn trim(by_session:&mut HashMap<String,Intent>,order:&mut Vec<String>) {
    if by_session.len()>MAX_INTENTS {
        let mut newest=by_session.iter().map(|(id,intent)|(id.clone(),intent.at,intent.sequence)).collect::<Vec<_>>();
        newest.sort_by(|a,b|b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)));
        newest.truncate(MAX_INTENTS);
        let keep=newest.into_iter().map(|(id,_,_)|id).collect::<std::collections::HashSet<_>>();
        by_session.retain(|id,_|keep.contains(id));
    }
    order.retain(|id|by_session.contains_key(id));
}

/// One lock covers the edit and its atomic private replacement, serializing same-store writers.
fn persist(file:Option<&Path>,by_session:&HashMap<String,Intent>,order:&[String]) {
    let Some(file)=file else{return};
    let rows=order.iter().filter_map(|id|by_session.get(id).map(|intent|(id.clone(),serde_json::json!(intent.at)))).collect::<serde_json::Map<_,_>>();
    if let Err(error)=awui_core::state::write_json_sync(file,&rows){eprintln!("awui: could not save resume intents: {error}");}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    struct TestDir(PathBuf);
    impl TestDir {
        fn new()->Self {
            let root=std::env::temp_dir().join(format!("awui-resume-intents-{}",rand::random::<u64>()));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }
        fn file(&self)->PathBuf { self.0.join("resume-intents.json") }
        fn fixture(&self,text:&str) {
            #[cfg(unix)] {
                use std::os::unix::fs::OpenOptionsExt;
                std::fs::OpenOptions::new().create(true).truncate(true).write(true).mode(0o600).open(self.file()).unwrap().write_all(text.as_bytes()).unwrap();
            }
            #[cfg(not(unix))]
            std::fs::write(self.file(),text).unwrap();
        }
    }
    impl Drop for TestDir { fn drop(&mut self) { let _=std::fs::remove_dir_all(&self.0); } }

    #[test]
    fn fresh_marks_are_oldest_first_and_survive_one_take_across_reopen() {
        let root=TestDir::new();
        let store=ResumeIntents::open(&root.0);
        store.mark_many(&["fake:second","fake:first","fake:second"],1_000.0);
        assert_eq!(store.all(1_000.0),["fake:second","fake:first"]);
        assert!(store.take("fake:second",1_000.0));
        assert!(!store.take("fake:second",1_000.0));
        assert_eq!(ResumeIntents::open(&root.0).all(1_000.0),["fake:first"]);
        assert!(!ResumeIntents::open(&root.0).take("fake:second",1_000.0));
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(root.file()).unwrap().permissions().mode()&0o777,0o600);
            assert_eq!(std::fs::metadata(&root.0).unwrap().permissions().mode()&0o777,0o700);
        }
    }

    #[test]
    fn an_expired_take_does_not_run_or_rewrite_the_intent() {
        let root=TestDir::new();
        let store=ResumeIntents::open(&root.0);
        store.mark_many(&["fake:stale"],1_000.0);
        let before=std::fs::read(root.file()).unwrap();
        assert!(!store.take("fake:stale",1_000.0+INTENT_TTL_MS+1.0));
        assert_eq!(std::fs::read(root.file()).unwrap(),before);
        assert!(store.all(1_000.0+INTENT_TTL_MS+1.0).is_empty());
        assert!(!ResumeIntents::open(&root.0).take("fake:stale",1_000.0+INTENT_TTL_MS+1.0));
    }

    #[test]
    fn invalid_duplicate_and_missing_work_never_creates_a_file() {
        let root=TestDir::new();
        let store=ResumeIntents::open(&root.0);
        store.mark_many(&["",&"x".repeat(MAX_SESSION_ID_LEN+1)],1_000.0);
        assert!(!store.take("fake:missing",1_000.0));
        assert!(!root.file().exists());
        store.mark_many(&["fake:one"],1_000.0);
        let before=std::fs::read(root.file()).unwrap();
        store.mark_many(&["fake:one","","fake:one"],2_000.0);
        assert!(!store.take("fake:missing",2_000.0));
        assert_eq!(std::fs::read(root.file()).unwrap(),before);
        assert_eq!(store.all(2_000.0),["fake:one"]);
        let id="x".repeat(MAX_SESSION_ID_LEN);
        store.mark_many(&[id.as_str()],2_000.0);
        assert_eq!(store.all(2_000.0),["fake:one".to_string(),id]);
    }

    #[test]
    fn batches_and_imports_stay_bounded_and_keep_the_newest() {
        let store=ResumeIntents::in_memory();
        let ids=(0..MAX_INTENTS+10).map(|i|format!("fake:{i}")).collect::<Vec<_>>();
        store.mark_many(&ids,1_000.0);
        assert_eq!(store.all(1_000.0).len(),MAX_INTENTS);
        assert_eq!(store.all(1_000.0)[0],"fake:0");
        store.mark_many(&["fake:new"],2_000.0);
        let kept=store.all(2_000.0);
        assert_eq!(kept.len(),MAX_INTENTS);
        assert!(kept.contains(&"fake:new".to_string()));
        assert!(kept.contains(&"fake:0".to_string()));
        assert!(!kept.contains(&format!("fake:{}",MAX_INTENTS-1)));
        assert_eq!(kept.last().unwrap(),"fake:new");

        let root=TestDir::new();
        let fixture=(0..60).rev().map(|i|format!("\"fake:{i}\":{}",i+1)).collect::<Vec<_>>().join(",");
        root.fixture(&format!("{{{fixture}}}"));
        let loaded=ResumeIntents::open(&root.0).all(61.0);
        assert_eq!(loaded.len(),MAX_INTENTS);
        assert_eq!(loaded.first().unwrap(),"fake:10");
        assert_eq!(loaded.last().unwrap(),"fake:59");
    }

    #[test]
    fn malformed_and_junk_files_are_ignored_without_repair_writes() {
        let root=TestDir::new();
        root.fixture("{not json");
        assert!(ResumeIntents::open(&root.0).all(0.0).is_empty());
        assert_eq!(std::fs::read_to_string(root.file()).unwrap(),"{not json");
        root.fixture(&format!("{{\"fake:ok\":1000,\"junk\":\"soon\",\"\":5,\"{}\":10,\"fake:null\":null}}","x".repeat(MAX_SESSION_ID_LEN+1)));
        let store=ResumeIntents::open(&root.0);
        assert_eq!(store.all(1_000.0),["fake:ok"]);
        assert!(store.take("fake:ok",1_000.0));
        assert!(ResumeIntents::open(&root.0).all(1_000.0).is_empty());
    }
}
