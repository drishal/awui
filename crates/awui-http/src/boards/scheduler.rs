//! One room's serial top-level turn, durable queue, and retry-carrying turn view.
//! A settled turn can leave only the queue behind it; an active turn persists by id.
const MAX_CLIENT_TURNS:usize=50;
#[derive(Debug,Clone,Default)]
pub struct Scheduler { generation:u64, queued:Vec<serde_json::Value>, active:Option<serde_json::Value>, client_turns:Vec<(String,serde_json::Value)> }
impl Scheduler {
    pub fn new()->Self{Self::default()}
    pub fn from_runtime(runtime:&serde_json::Value)->Self{let mut scheduler=Self::default();scheduler.restore(runtime);scheduler}
    pub fn restore(&mut self,runtime:&serde_json::Value){
        self.generation=runtime.get("generation").and_then(serde_json::Value::as_u64).unwrap_or(0);
        self.queued=runtime.get("queue").and_then(serde_json::Value::as_array).cloned().unwrap_or_default();
        self.client_turns=runtime.get("clientTurns").and_then(serde_json::Value::as_array).cloned().unwrap_or_default().into_iter().filter_map(|entry|Some((entry.get("clientId")?.as_str()?.to_string(),entry.get("turn")?.clone()))).collect();
        self.trim_clients();
    }
    pub fn queued(&self)->Vec<serde_json::Value>{self.queued.clone()}
    pub fn active(&self)->Option<serde_json::Value>{self.active.clone()}
    pub fn running(&self)->bool{self.active.is_some()}
    pub fn client(&self,id:Option<&str>)->Option<serde_json::Value>{self.client_turns.iter().find(|(key,_)|Some(key.as_str())==id).map(|(_,turn)|turn.clone())}
    pub fn remember(&mut self,client:Option<&str>,turn:serde_json::Value){
        let Some(client)=client else{return;};self.client_turns.retain(|(key,_)|key!=client);self.client_turns.push((client.into(),turn));self.trim_clients();
    }
    fn trim_clients(&mut self){let over=self.client_turns.len().saturating_sub(MAX_CLIENT_TURNS);self.client_turns.drain(..over);}
    pub fn next(&mut self,direct:Vec<String>,now:i64)->Option<serde_json::Value>{
        let mut stored=self.queued.first()?.clone();self.queued.remove(0);
        stored["state"]=serde_json::json!("running");stored["directMemberIds"]=serde_json::json!(direct);stored["startedAt"]=serde_json::json!(now);stored["endedAt"]=serde_json::Value::Null;
        self.active=Some(stored.clone());
        let self_client=stored.get("clientId").and_then(serde_json::Value::as_str).map(str::to_string);
        self.remember(self_client.as_deref(),stored.clone());Some(stored)
    }
    pub fn finish(&mut self){self.active=None;}
    pub fn stop_generation(&mut self){self.generation+=1;}
    pub fn generation(&self)->u64{self.generation}
    pub fn clear_queue(&mut self){self.queued.clear();}
    pub fn cancel(&mut self,id:&str)->bool{let before=self.queued.len();self.queued.retain(|turn|turn["id"].as_str()!=Some(id));before!=self.queued.len()}
    pub fn runtime(&self)->serde_json::Value {serde_json::json!({"activeTurnId":self.active.as_ref().and_then(|turn|turn["id"].as_str()),"queue":self.queued,"generation":self.generation,"clientTurns":self.client_turns.iter().map(|(id,turn)|serde_json::json!({"clientId":id,"turn":turn})).collect::<Vec<_>>()})}
}
#[cfg(test)]
mod tests{
    use super::*;use serde_json::json;
    #[test]
    fn one_turn_runs_serially_and_its_retry_replays_the_saved_view(){
        let mut scheduler=Scheduler::new();
        assert!(scheduler.next(vec!["a".into()],1).is_none());
        scheduler.queued.push(json!({"id":"turn1","text":"queued","mentions":[],"queuedAt":1,"clientId":"ca"}));
        scheduler.queued.push(json!({"id":"turn2","text":"second","mentions":[],"queuedAt":2}));
        assert_eq!(scheduler.next(vec!["a".into()],2).unwrap()["id"],"turn1");
        assert_eq!(scheduler.client(Some("ca")).unwrap()["state"],"running");
        assert_eq!(scheduler.queued().len(),1);
        scheduler.finish();assert!(scheduler.next(vec!["b".into()],3).is_some());assert_eq!(scheduler.runtime()["queue"].as_array().unwrap().len(),0);
    }
    #[test]
    fn persisted_queue_restores_without_auto_running_or_losing_client_ids(){
        let runtime=json!({"activeTurnId":null,"queue":[{"id":"t3","text":"queued","mentions":[],"queuedAt":3,"clientId":"c3"}],"generation":2,"clientTurns":[{"clientId":"c2","turn":{"id":"t2","state":"stopped"}}]});
        let mut scheduler=Scheduler::from_runtime(&runtime);assert_eq!(scheduler.queued().len(),1);assert!(!scheduler.running());
        assert_eq!(scheduler.client(Some("c2")).unwrap()["state"],"stopped");assert_eq!(scheduler.next(vec![],5).unwrap()["id"],"t3");assert_eq!(scheduler.runtime()["activeTurnId"],"t3");
    }
}
