//! Routine guard and background verdict (`src/server/routine-precheck.ts` and
//! `routine-runner.ts`). Rule 5 applies: only a settled run can write an outcome.
use std::sync::Arc;

use awui_harness::chats::{Chat, Status};
use serde_json::Value;


use crate::routines::{Outcome,SharedRoutineRuns};

pub const PRECHECK_TIMEOUT_MS: u64=30_000;

/// A missed slot reads as "5 h", "40 min", or "2 days" in the run's history.
pub fn late_words(ms:i64)->String{
    let minutes=((ms as f64)/60_000.0).round() as i64;
    if minutes<60{return format!("{minutes} min")}
    let hours=((minutes as f64)/60.0).round() as i64;
    if hours<48{format!("{hours} h")}else{format!("{} days",((hours as f64)/24.0).round() as i64)}
}

/// Fail this slot rather than opening an agent when the guard has no work.
pub async fn precheck(command:&str,cwd:&str,timeout_ms:u64)->Result<(),String>{
    let mut process=tokio::process::Command::from(awui_core::process::shell_line(command));
    process.current_dir(cwd).kill_on_drop(true)
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let child=match process.spawn() {
        Ok(child)=>child,
        Err(error)=>return Err(format!("precheck could not start: {}",first(&error.to_string(),200))),
    };
    match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms),child.wait_with_output()).await{
        Err(_)=>Err(format!("precheck timed out after {}",if timeout_ms>=1000 {format!("{} s",timeout_ms/1000)}else{format!("{timeout_ms} ms")})),
        Ok(Err(error))=>Err(format!("precheck could not start: {}",first(&error.to_string(),200))),
        Ok(Ok(done)) if done.status.success()=>Ok(()),
        Ok(Ok(done))=>{
            let mut text=String::from_utf8_lossy(&done.stdout).to_string();
            text.push_str(&String::from_utf8_lossy(&done.stderr));
            let detail=first(&text.chars().take(4000).collect::<String>(),200);
            let code=done.status.code().unwrap_or(1);
            Err(if detail.is_empty(){format!("precheck exited {code}")}else{format!("precheck exited {code}: {detail}")})
        }
    }
}
fn first(text:&str,cap:usize)->String{text.lines().map(str::trim).find(|line|!line.is_empty()).map(|line|line.chars().take(cap).collect()).unwrap_or_default()}
fn post_line(text:&str)->Option<String>{
    text.lines().map(|line|line.trim_start_matches(|c:char|c==' '||['>','#','*','+','-'].contains(&c)).replace(&['*','_','`'][..],"")).map(|line|line.trim().to_string()).find(|line|!line.is_empty()).map(|line|if line.len()>200{format!("{}…",line.chars().take(200).collect::<String>())}else{line})
}

/// Only assistant text after this routine's prompt can be its answer.
pub fn answer_text(chat:&Chat)->String{
    let items=chat.items();
    let mut parts=Vec::new();
    for item in items.into_iter().rev(){
        if item.get("kind").and_then(Value::as_str)==Some("user"){break}
        if item.get("kind").and_then(Value::as_str)==Some("assistant") {
            if let Some(text)=item.get("text").and_then(Value::as_str){parts.push(text.to_string())}
        }
    }
    parts.reverse();parts.join("\n\n").trim().to_string()
}

/// An idle status after a reported error remains failed. A quiet answer means
/// no note, rather than pretending that silence is something useful to post.
pub fn verdict(chat:&Chat)->(Outcome,Option<String>){
    let mut error=None;
    let items=chat.items();
    for item in items.into_iter().rev(){
        if item.get("kind").and_then(Value::as_str)==Some("user"){break}
        if item.get("kind").and_then(Value::as_str)==Some("notice")&&item.get("level").and_then(Value::as_str)==Some("error") {
            if error.is_none() { error=item.get("text").and_then(Value::as_str).map(str::to_string); }
        }
        if let Some(value)=item.get("error").and_then(Value::as_str){error=Some(value.to_string())}
    }
    if chat.status()==Status::Error||error.is_some(){return(Outcome::Failed,error.and_then(|text|post_line(&text)))}
    let answer=answer_text(chat);
    let quiet=answer.split_whitespace().next().is_some_and(|word|word.trim_matches(|c:char|!c.is_alphabetic()).eq_ignore_ascii_case("quiet"));
    if answer.is_empty()||quiet {(Outcome::Quiet,None)}else{(Outcome::Posted,post_line(&answer))}
}

/// Own the session even while its approval waits. This prevents a newly named
/// native transcript from suddenly appearing as an ordinary user's session.
pub async fn observe_sessions(chat:&Arc<Chat>,runs:&SharedRoutineRuns,run_id:&str,origin:impl Fn(&str)){
    let mut seen=None;
    loop{
        let session=chat.session_id();
        if session!=seen&&let Some(session)=session{
            origin(&session);
            runs.lock().await.attach(run_id,&chat.chat_id,Some(&session)).await;
            seen=Some(session);
        }
        if matches!(chat.status(),Status::Idle|Status::Error|Status::Disposed)&&chat.pending_requests().is_empty(){break}
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

pub async fn settle(chat:&Arc<Chat>,runs:&SharedRoutineRuns,run_id:&str)->(Outcome,Option<String>){
    let (outcome,detail)=verdict(chat);
    let at=now_ms();
    let mut history=runs.lock().await;
    history.attach(run_id,&chat.chat_id,chat.session_id().as_deref()).await;
    history.finish(run_id,outcome,detail.as_deref(),at).await;
    (outcome,detail)
}
fn now_ms()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|span|span.as_millis()as i64).unwrap_or(0)}

#[cfg(test)]
mod tests{
    use super::*;
    #[tokio::test]async fn a_failed_precheck_is_a_skip_and_bounded_timeout(){
        let dir=std::env::temp_dir().join(format!("awui-precheck-{}",rand::random::<u64>()));std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(precheck("echo nothing to review; exit 3",dir.to_str().unwrap(),30_000).await,Err("precheck exited 3: nothing to review".to_string()));
        assert_eq!(precheck("sleep 1",dir.to_str().unwrap(),15).await,Err("precheck timed out after 15 ms".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_real_harness_turn_reports_posted_quiet_and_failed_evidence(){
        let adapter=awui_harness::fake::FakeAdapter::new(None,None);
        let workspace=awui_core::workspaces::WorkspaceInfo{id:"w".to_string(),path:"/tmp".to_string(),name:"tmp".to_string(),direnv:None};
        let chats=awui_harness::chats::Chats::new();
        for (prompt,expected,detail) in [("Review today's commits",Outcome::Posted,Some("Echo: Review today's commits".to_string())),("silent",Outcome::Quiet,None),("fail",Outcome::Failed,Some("Fake failure".to_string()))] {
            let chat=chats.create(&adapter,workspace.clone());
            chat.send(prompt);
            for _ in 0..300 {if chat.status()==Status::Idle {break} tokio::time::sleep(std::time::Duration::from_millis(10)).await;}
            let (outcome,text)=verdict(&chat);
            assert_eq!(outcome,expected);
            match detail {Some(detail)=>assert_eq!(text.as_ref(),Some(&detail)),None=>assert_eq!(text,None)}
        }
    }

    #[tokio::test]
    async fn late_session_ownership_is_recorded_before_the_verdict(){
        let dir=std::env::temp_dir().join(format!("awui-routine-hide-{}",rand::random::<u64>()));std::fs::create_dir_all(&dir).unwrap();
        let history=std::sync::Arc::new(tokio::sync::Mutex::new(crate::routines::RoutineRuns::read(&dir)));
        let routine=serde_json::from_str::<crate::routines::Routine>(&serde_json::json!({
            "id":"r1","name":"Night","prompt":"ask","harnessId":"fake","workspaceId":"project","cadence":{"kind":"once","at":4000000000000_i64}
        }).to_string()).unwrap();
        let started=history.lock().await.start(&routine,0).await.unwrap();
        let adapter=awui_harness::fake::FakeAdapter::new(None,None);
        let workspace=awui_core::workspaces::WorkspaceInfo{id:"w".to_string(),path:dir.to_string_lossy().into(),name:"tmp".to_string(),direnv:None};
        let chats=awui_harness::chats::Chats::new();
        let chat=chats.create(&adapter,workspace);
        chat.send("ask");
        let waiting=history.clone();
        let observing=chat.clone();
        let task=tokio::spawn(async move{observe_sessions(&observing,&waiting,&started.id,|_|{}).await;});
        tokio::time::timeout(std::time::Duration::from_secs(2),async{while chat.pending_requests().is_empty(){tokio::time::sleep(std::time::Duration::from_millis(5)).await}}).await.expect("an approval must remain pending until answered");
        let held=history.lock().await.list(Some("r1"),1).into_iter().next().unwrap();
        assert_eq!(held.outcome,Outcome::Launched);
        let session=held.session_id.expect("a running fake session is named");
        assert!(session.starts_with("fake:"));
        assert!(history.lock().await.is_hidden(&session));
        let pending=chat.pending_requests().first().expect("the parked plain approval").clone();
        let answer=serde_json::json!({"kind":"confirm","confirmed":false});
        chat.answer(pending["id"].as_str().unwrap(),answer,None).unwrap();
        task.await.unwrap();
        let _=std::fs::remove_dir_all(&dir);
    }
}
