//! Routine and heartbeat target lifecycle (`src/server/routine-runner.ts`,
//! `routines-timer.ts`, `heartbeat-runner.ts`). State stores hide prompt-owned
//! sessions; this module only resolves real targets and performs real launches.
use std::sync::Arc;

use awui_harness::chats::Chat;
use serde_json::{Value,json};

use crate::app::AppState;
use crate::routines::{Heartbeat, Outcome, Routine};

/// The two target shapes a routine can take. A bot uses the Board profile,
/// never a caller-supplied identity; a room goes into the ordinary room queue.
#[derive(Debug)]
pub struct LaunchResult {
    pub chat_id: Option<String>,
    pub run_id: String,
    pub room_id: Option<String>,
}

/// Read one saved routine through one shared catalogue. No second open per tick.
pub async fn run_now(state: &AppState, routine: &Routine, prompt: &str) -> Result<LaunchResult, axum::response::Response> {
    let Some(adapter)=state.adapter_for(&routine.harness_id) else {
        return Err(crate::runtime_runs::fail_new_run(state,routine,"The routine's harness is not available".to_string()).await);
    };
    let workspace=match state.workspaces().get(&routine.workspace_id).await {
        Ok(workspace)=>workspace,
        Err(error)=>return Err(fail_new_run(state,routine,error.message.clone()).await),
    };
    if !routine.precheck.is_empty() {
        if let Err(reason)=crate::routine_runner::precheck(&routine.precheck,&workspace.path,crate::routine_runner::PRECHECK_TIMEOUT_MS).await {
            let mut history=state.routine_runs().lock().await;
            let run=history.start(routine,now_ms()).await.map_err(|message|crate::app::error_response(axum::http::StatusCode::CONFLICT,"routine_failed",&message,None))?;
            history.finish(&run.id,Outcome::Skipped,Some(&reason),now_ms()).await;
            drop(history);
            state.routines().lock().await.mark_outcome(&routine.id,Outcome::Skipped,Some(&reason),now_ms()).await;
            return Err(crate::app::error_response(axum::http::StatusCode::CONFLICT,"routine_skipped",&reason,None));
        }
    }
    if let Some(room_id)=routine.room_id.as_deref() {
        let Some(room)=state.boards().room(room_id) else {return Err(crate::app::error_response(axum::http::StatusCode::NOT_FOUND,"no_room","No such room",None))};
        if room.archived{return Err(crate::app::error_response(axum::http::StatusCode::CONFLICT,"room_archived","This room is archived; its transcript stays readable",None))}
        let Some(member)=room.members.iter().find(|member|member.can_lead).or_else(||room.members.iter().min_by_key(|member|member.rank)) else {return Err(crate::app::error_response(axum::http::StatusCode::CONFLICT,"no_lead","This room has no lead: pick one in its members",None))};
        let turn_id=awui_harness::chats::uuid_v4();
        if let Err(response)=crate::app::post_room_turn(state,room_id,prompt,&member.id,&turn_id).await {
            let reason=axum::body::to_bytes(response.into_body(),64*1024).await.ok().and_then(|bytes|serde_json::from_slice::<Value>(&bytes).ok()).and_then(|value|value.get("message").and_then(Value::as_str).map(str::to_string)).unwrap_or_else(||"The room post was refused".to_string());
            return Err(fail_new_run(state,routine,reason).await)
        }
        let run=state.routine_runs().lock().await.start(routine,now_ms()).await.map_err(|message|crate::app::error_response(axum::http::StatusCode::CONFLICT,"routine_failed",&message,None))?;
        let detail=format!("posted into room \"{}\"",room.name);
        state.routine_runs().lock().await.finish(&run.id,Outcome::Posted,Some(&detail),now_ms()).await;
        state.routines().lock().await.mark_outcome(&routine.id,Outcome::Posted,Some(&detail),now_ms()).await;
        return Ok(LaunchResult{chat_id:None,run_id:run.id,room_id:Some(room_id.to_string())});
    }
    let bot=match routine.bot_id.as_deref().map(|bot_id|{
        state.boards().bot(bot_id).filter(|bot|bot.harness_id==routine.harness_id).ok_or_else(||"No such bot profile for this routine's harness".to_string())
    }).transpose() {
        Ok(bot)=>bot,
        Err(reason)=>return Err(fail_new_run(state,routine,reason).await),
    };
    let options=state.chats().unattended_options(adapter.as_ref(),&workspace);
    let chat=state.chats().create_with_options(adapter.as_ref(),workspace,None,Vec::new(),Some(options));
    // The routine drives this chat from open through settle: the idle cleanup must not take it between open and send.
    let work=chat.reserve_work();
    chat.hide();
    let run=state.routine_runs().lock().await.start(routine,now_ms()).await.map_err(|message|crate::app::error_response(axum::http::StatusCode::CONFLICT,"routine_failed",&message,None))?;
    state.routine_runs().lock().await.attach(&run.id,&chat.chat_id,chat.session_id().as_deref()).await;
    if let Some(bot)=bot {
        chat.attach_bot(&bot.id,&bot.name,&bot.harness_id);
        if let Err(reason)=apply_bot(&bot,&chat,adapter.as_ref()){
            chat.dispose("The bot's startup settings were refused");
            state.chats().remove(&chat.chat_id);
            return Err(fail_with_history(state,routine,&run.id,reason).await)
        }
    }
    chat.send_as(prompt,Some("agent"));
    let records=state.routine_runs().clone();
    let follow=state.clone();
    let emitted=chat.clone();
    let run_id=run.id.clone();
    let routine=routine.clone();
    let bot_title=chat.bot_identity();
    tokio::spawn(async move {
        crate::routine_runner::observe_sessions(&emitted,&records,&run_id,|session|{
            follow.session_marks().set_origin_bot(session,"routine",bot_title.as_ref().map(|bot|bot.0.as_str()));
        }).await;
        let (outcome,detail)=crate::routine_runner::settle(&emitted,&records,&run_id).await;
        drop(work);
        follow.routines().lock().await.mark_outcome(&routine.id,outcome,detail.as_deref(),now_ms()).await;
        if outcome==Outcome::Posted&&let Some(text)=detail{follow.notifier().notify(crate::notify::NewNote::done(&emitted.chat_id,emitted.session_id(),&routine.name,&text),None);}
    });
    Ok(LaunchResult{chat_id:Some(chat.chat_id.clone()),run_id:run.id,room_id:None})
}

fn apply_bot(bot:&crate::boards::BotRecord,chat:&Arc<Chat>,adapter:&dyn awui_harness::types::Adapter)->Result<(),String>{
    let mut config=serde_json::Map::new();
    if let Some(model)=&bot.model{config.insert("model".into(),json!(model));}
    if let Some(thinking)=&bot.thinking_level{config.insert("thinkingLevel".into(),json!(thinking));}
    if adapter.capabilities().supports_permission_mode&&let Some(mode)=&bot.permission_mode{config.insert("permissionMode".into(),json!(mode));}
    chat.set_config(&Value::Object(config)).map_err(|(_status,message)|message.to_string()).map(|_| ())
}
pub(crate) async fn fail_new_run(state:&AppState,routine:&Routine,reason:String)->axum::response::Response{
    let run=state.routine_runs().lock().await.start(routine,now_ms()).await.ok();
    if let Some(run)=run{fail_with_history(state,routine,&run.id,reason.clone()).await}else{crate::app::error_response(axum::http::StatusCode::CONFLICT,"routine_failed",&reason,None)}
}
async fn fail_with_history(state:&AppState,routine:&Routine,run_id:&str,reason:String)->axum::response::Response{
    state.routine_runs().lock().await.finish(run_id,Outcome::Failed,Some(&reason),now_ms()).await;
    state.routines().lock().await.mark_outcome(&routine.id,Outcome::Failed,Some(&reason),now_ms()).await;
    crate::app::error_response(axum::http::StatusCode::CONFLICT,"routine_failed",&reason,None)
}


/// fast second timer tick while the first precheck has not yet sent its prompt.
pub async fn claim_routine(state:&AppState,routine_id:&str,slot:Option<i64>,now:i64)->Option<Routine>{
    let (routine, write) = { let mut store=state.routines().lock().await; store.claim_ran(routine_id,slot,now).await? };
    write.land().await;
    Some(routine)
}

/// One heartbeat owner lookup and prompt send. A live owner is used as-is.
/// A known closed owner resumes with its adapter's own record and workspace.
pub async fn run_heartbeat(state:&AppState,beat:&Heartbeat)->Outcome{
    crate::heartbeat_runner::send_due(state,beat).await
}

/// Both cadence and exact-owner heartbeat stores claim before the prompt. No
/// slot repeats while another tick is still resolving or sending its target.
pub async fn start_due(state:&AppState,now:i64)->Vec<String>{
    let due=state.routines().lock().await.due(now);
    let mut started=Vec::new();
    for routine in due {
        let claimed = { let mut store=state.routines().lock().await; store.claim_ran(&routine.id,routine.next_run_at,now).await };
        let Some((_, write)) = claimed else { continue };
        write.land().await;
        let late=routine.next_run_at.map(|slot|now-slot).unwrap_or(0);
        if routine.grace_minutes>0&&late>routine.grace_minutes*60_000 {
            let reason=format!("missed its slot by {} (grace {} min)",crate::routine_runner::late_words(late),routine.grace_minutes);
            state.routines().lock().await.mark_outcome(&routine.id,Outcome::Skipped,Some(&reason),now).await;
            continue;
        }
        match run_now(state,&routine,&routine.prompt).await {
            Ok(_)=>started.push(routine.id),
            Err(response)=>state.log(&format!("routine \"{}\" did not start: {}",routine.name,response.status())),
        }
    }
    started
}

pub async fn start_due_heartbeats(state:&AppState,now:i64)->Vec<String>{
    let due=state.heartbeats().lock().await.due(now);
    let mut started=Vec::new();
    for beat in due {
        let claimed = { let mut store=state.heartbeats().lock().await; store.claim_ran(&beat.id,beat.next_run_at,now).await };
        let Some((claimed, write)) = claimed else { continue };
        write.land().await;
        if run_heartbeat(state,&beat).await==Outcome::Launched{started.push(claimed.id);}
    }
    started
}


fn now_ms()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|span|span.as_millis()as i64).unwrap_or(0)}
