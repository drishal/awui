//! Owner-scoped heartbeat lifecycle (`src/server/heartbeat-runner.ts`).
//! Only the exact saved native session receives a due prompt. The existing Chat
//! manager supplies the same writer when open; a closed known session resumes.
use crate::app::AppState;
use crate::routines::Heartbeat;
use awui_harness::chats::{Chat, Status};
use crate::routines::Outcome;

/// Locate the existing owner target rather than synthesizing a new chat. Known
/// native sessions are validated through the harness's own listing, never a token.
pub async fn owner_target(state:&AppState,beat:&Heartbeat)->Result<Option<std::sync::Arc<Chat>>,String>{
    if let Some(chat)=state.chats().live_for(&beat.owner_harness_id,&beat.owner_native_id){
        if chat.status()!=Status::Disposed {return Ok(Some(chat))}
    }
    let Some(adapter)=state.adapter_for(&beat.owner_harness_id) else {return Err(format!("no {} adapter",beat.owner_harness_id))};
    let matched=tokio::task::spawn_blocking({
        let adapter=adapter.clone();let cwd=pathbuf(&beat.workspace_path);
        let native=beat.owner_native_id.clone();move||{
            let paths=vec![cwd.clone()];
            adapter.recent_sessions(&paths,200).into_iter().find(|session|session.native_id==native)
        }
    }).await.map_err(|error|error.to_string())?;
    if matched.is_none(){
        return Ok(None)
    }
    let workspace=if let Some(open)=state.workspaces().opened().into_iter().find(|workspace|workspace.path==beat.workspace_path) {
        open
    } else {
        state.workspaces().open(&beat.workspace_path).await.map_err(|_|"its workspace is not open".to_string())?
    };
    let history={let reader=adapter.clone();let cwd=pathbuf(&beat.workspace_path);let native=beat.owner_native_id.clone();tokio::task::spawn_blocking(move||reader.history(&cwd,&native)).await.unwrap_or_default()};
    if let Some(chat)=state.chats().live_for(&beat.owner_harness_id,&beat.owner_native_id){
        if chat.status()!=Status::Disposed {return Ok(Some(chat));}
    }
    let chat=state.chats().create_with(adapter.as_ref(),workspace,Some(&beat.owner_native_id),history);
    Ok(Some(chat))
}
fn pathbuf(path:&str)->std::path::PathBuf{std::path::PathBuf::from(path)}

/// One due beat claims itself before any work. Missing owners and busy owners
/// spend the slot but never expand its prompt into a second target or new process.
pub async fn send_due(state:&AppState,beat:&Heartbeat)->Outcome{
    match owner_target(state,beat).await{
        Err(reason)=>{heartbeat_outcome(state,&beat.id,Outcome::Skipped,Some(&reason)).await;Outcome::Skipped},
        Ok(None)=>{heartbeat_outcome(state,&beat.id,Outcome::Skipped,Some(&format!("the {} session that scheduled this no longer exists",beat.owner_harness_id))).await;Outcome::Skipped},
        Ok(Some(chat))=>{
            if matches!(chat.status(),Status::Running|Status::Compacting){
                heartbeat_outcome(state,&beat.id,Outcome::Skipped,Some("its chat is busy")).await;
                Outcome::Skipped
            }else{
                chat.send_as(&beat.prompt,Some("agent"));
                heartbeat_outcome(state,&beat.id,Outcome::Launched,None).await;
                state.notifier().notify(crate::notify::NewNote::done(&chat.chat_id,chat.session_id(),&format!("Heartbeat: {}",beat.name),&beat.prompt.chars().take(200).collect::<String>()),None);
                Outcome::Launched
            }
        }
    }
}
async fn heartbeat_outcome(state:&AppState,id:&str,outcome:Outcome,detail:Option<&str>){
    state.heartbeats().lock().await.outcome(id,outcome,detail).await;
}
