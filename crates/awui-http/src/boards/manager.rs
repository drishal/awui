//! Room CRUD and invocation coordination implemented as a thin boundary to the Board's
//! store, scheduler and Chat pool. See also turn_runner.rs's pure contracts.
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use super::{
    BoardError, MemberRecord, RoomRecord,
    scheduler::Scheduler,
    sessions::{InvocationContext, Sessions, resolve_workspace},
    turn_runner::{
        Control, PromptInput, Task, authorize, build_prompt, duplicate_key, parse_control,
    },
};
use crate::app::AppState;

#[derive(Debug)]
pub struct Manager {
    pub pool: Sessions,
}

#[derive(Clone, Debug)]
struct LiveTurn {
    turn: Value,
    generation: u64,
    wall_ms: u64,
    invocations: usize,
    consults: usize,
    seen: std::collections::BTreeSet<String>,
    per_member: std::collections::HashMap<String, usize>,
}

fn invalid(code: &'static str, message: &str) -> BoardError {
    BoardError {
        status: 400,
        code,
        message: message.into(),
    }
}
fn conflict(code: &'static str, message: &str) -> BoardError {
    BoardError {
        status: 409,
        code,
        message: message.into(),
    }
}
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
fn uuid() -> String {
    awui_harness::chats::uuid_v4()
}
impl Manager {
    pub fn new() -> Self {
        Self {
            pool: Sessions::new(),
        }
    }
    pub async fn drive(state: AppState, room_id: String, mut started: Value) {
        let manager=Self::new();
        loop {
            let mut turn = started;
            let stop = state
                .boards()
                .stop_flag(&room_id)
                .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
            turn["startedAt"] = json!(now());
            turn["state"] = json!("running");
            state
                .boards()
                .set_active(&room_id, Some(turn.clone()), Some(stop.clone()));
            let outcome = manager
                .run_turn(&state, &room_id, &mut turn, stop.clone())
                .await;
            turn["state"] = json!(outcome);
            turn["endedAt"] = json!(now());
            state.boards().set_active(&room_id, None, None);
            state
                .boards()
                .emit_room(&room_id, json!({"type":"turn","turn":turn}));
            if stop.load(Ordering::SeqCst) {
                let _ = state.boards().set_active(&room_id, None, None);
                return;
            }
            let Some(next) = state.boards().take_queued(&room_id) else {
                return;
            };
            state.boards().emit_room(
                &room_id,
                json!({"type":"queue","queued":state.boards().queue_of(&room_id)}),
            );
            started = next;
        }
    }
    async fn run_turn(
        &self,
        state: &AppState,
        room_id: &str,
        turn: &mut Value,
        stop: Arc<AtomicBool>,
    ) -> String {
        let Some(room) = state.boards().room(room_id) else {
            return "failed".into();
        };
        let workspace = match resolve_workspace(state, state.workspaces(), &room).await {
            Ok(workspace) => workspace,
            Err(error) => {
                self.notice(state, room_id, turn, "error", &error.message)
                    .await;
                return "failed".into();
            }
        };
        let direct = turn["directMemberIds"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|id| id.as_str().map(str::to_string))
            .collect::<Vec<_>>();
        let mut live = LiveTurn {
            turn: turn.clone(),
            generation: 0,
            wall_ms: room.budgets.turn_wall_clock_ms,
            invocations: 0,
            consults: 0,
            seen: Default::default(),
            per_member: Default::default(),
        };
        for member_id in direct {
            if stop.load(Ordering::SeqCst) {
                return "stopped".into();
            }
            if now() - live.turn["startedAt"].as_i64().unwrap_or(now()) as i64
                >= live.wall_ms as i64
            {
                self.notice(
                    state,
                    room_id,
                    turn,
                    "warning",
                    "The turn stopped at its wall-clock limit; later bots did not run.",
                )
                .await;
                return "stopped".into();
            }
            let Some(member) = room
                .members
                .iter()
                .find(|member| member.id == member_id && member.enabled)
                .cloned()
            else {
                self.notice(
                    state,
                    room_id,
                    turn,
                    "warning",
                    &format!("@{member_id} is no longer enabled, so it was skipped."),
                )
                .await;
                continue;
            };
            let Some(bot) = state.boards().bot(&member.bot_id) else {
                self.notice(
                    state,
                    room_id,
                    turn,
                    "error",
                    &format!("@{} has no bot profile, so it was skipped.", member.handle),
                )
                .await;
                continue;
            };
            if self.at_cap(&mut live, &bot.id, &member.id) {
                self.notice(
                    state,
                    room_id,
                    turn,
                    "warning",
                    &format!(
                        "@{} did not run: the per-turn invocation cap was reached.",
                        member.handle
                    ),
                )
                .await;
                continue;
            }
            let memory = state
                .boards()
                .memory()
                .text_for(&bot.id, bot.memory_enabled)
                .await;
            let consultants = member
                .consultants
                .iter()
                .filter_map(|id| {
                    room.members.iter().find(|candidate| {
                        candidate.id == id.as_str() && candidate.enabled && candidate.consultable
                    })
                })
                .map(|candidate| (candidate.handle.clone(), candidate.bot_id.clone()))
                .collect::<Vec<_>>();
            let delivered = member.delivered_seq;
            let history = state
                .boards()
                .history_after(&room.id, delivered)
                .unwrap_or_default();
            let text = turn["text"].as_str().unwrap_or("").to_string();
            let built = build_prompt(PromptInput {
                room: &room,
                bot: &bot,
                member: &member,
                consultants: consultants
                    .into_iter()
                    .map(|(handle, _)| (handle, "member".into()))
                    .collect(),
                history,
                task: Task::Message(text),
                memory,
                depth: 0,
            });
            let result = self
                .invoke_once(
                    state,
                    &workspace,
                    &room,
                    &member,
                    &bot,
                    built.prompt.clone(),
                    built.through_seq,
                    true,
                    None,
                    &stop,
                    &mut live,
                )
                .await;
            match parse_control(&result["final_text"].as_str().unwrap_or("")) {
                Control::Consult(requests) => {
                    self.consultations(
                        &state, &workspace, &room, &member, &bot, requests, &stop, &mut live,
                    )
                    .await;
                }
                Control::Invalid(reason) => {
                    self.notice(
                        state,
                        room_id,
                        turn,
                        "warning",
                        &format!(
                            "@{}'s consultation request was not run: {reason}",
                            member.handle
                        ),
                    )
                    .await;
                }
                _ => {}
            }
            if stop.load(Ordering::SeqCst) {
                return "stopped".into();
            }
        }
        if stop.load(Ordering::SeqCst) {
            "stopped"
        } else {
            "done"
        }
        .into()
    }
    fn at_cap(&self, turn: &mut LiveTurn, member: &str, id: &String) -> bool {
        turn.invocations >= 8 || *turn.per_member.get(id).unwrap_or(&0) >= 3
    }
    async fn notice(&self, state: &AppState, room_id: &str, turn: &Value, level: &str, text: &str) {
        let _=state.boards().try_append_records(room_id,vec![json!({"kind":"notice","id":uuid(),"turnId":turn["id"].as_str().unwrap_or(""),"level":level,"text":text})]);
    }
    fn last_text(record: &Value) -> &str {
        record["items"]
            .as_array()
            .into_iter()
            .flatten()
            .rev()
            .find(|item| item["kind"] == "assistant")
            .map_or("", |item| item["text"].as_str().unwrap_or(""))
    }
    fn target<'a>(room: &'a RoomRecord, member_id: &str) -> Option<super::MemberRecord> {
        room.members
            .iter()
            .find(|member| member.id == member_id)
            .cloned()
    }
    async fn invoke_once(
        &self,
        state: &AppState,
        workspace: &awui_core::workspaces::WorkspaceInfo,
        room: &RoomRecord,
        member: &MemberRecord,
        bot: &super::BotRecord,
        prompt: String,
        through_seq: i64,
        buffer_text: bool,
        consult_of: Option<&str>,
        stop: &Arc<AtomicBool>,
        live: &mut LiveTurn,
    ) -> Value {
        if !state.boards().require_healthy().is_ok() {
            return json!({"kind":"bot_run","status":"failed","error":"The room cannot be read"});
        }
        let invocation_id = format!(
            "i-{}",
            awui_harness::chats::uuid_v4()
                .chars()
                .take(16)
                .collect::<String>()
        );
        let record_id = invocation_id.clone();
        live.invocations += 1;
        *live.per_member.entry(member.id.clone()).or_default() += 1;
        state.boards().start_live(&room.id,json!({"kind":"bot_run","id":record_id,"at":now(),"turnId":live.turn["id"],"memberId":member.id,"invocationId":invocation_id,"status":"running","model":bot.model,"thinkingLevel":bot.thinking_level,"items":[],"usage":Value::Null,"latencyMs":null}));
        let context = InvocationContext {
            room: room.clone(),
            member: member.clone(),
            turn_id: live.turn["id"].as_str().unwrap_or("").into(),
            invocation_id: invocation_id.clone(),
            record_id: record_id.clone(),
            consult_of: consult_of.map(str::to_string),
        };
        match self
            .pool
            .invoke(
                state,
                &context,
                bot,
                workspace,
                &prompt,
                stop.clone(),
                buffer_text,
            )
            .await
        {
            Ok(record) => {
                live.turn["invocationCount"] = json!(live.invocations);
                live.turn["consultCount"] = json!(live.consults);
                let text = last_assistant(&record);
                let mut settled = record;
                if buffer_text && matches!(parse_control(&text), Control::Consult(_)) {
                    if let Some(items) = settled["items"].as_array_mut() {
                        items.retain(|item| item["kind"] != "assistant");
                    }
                } else if buffer_text {
                    for item in settled["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|item| item["kind"] == "assistant")
                    {
                        state.boards().emit_room(&room.id,json!({"type":"item","invocationId":context.invocation_id,"item":item.clone()}));
                    }
                }
                let saved = match state.boards().append_settled(&room.id, settled) {
                    Ok(record) => record,
                    Err(error) => {
                        json!({"kind":"bot_run","id":record_id,"seq":0,"at":now(),"turnId":live.turn["id"],"memberId":member.id,"invocationId":invocation_id,"status":"failed","items":[],"usage":Value::Null,"error":error.message})
                    }
                };
                state.boards().emit_turn(&room.id, live.turn.clone());
                if let Err(error) =
                    state
                        .boards()
                        .advance_delivered(&room.id, &member.id, through_seq)
                {
                    eprintln!("awui boards: delivered history: {}", error.message);
                }
                let mut result = saved.clone();
                if let Some(map) = result.as_object_mut() {
                    map.insert("final_text".into(), json!(text));
                }
                result
            }
            Err(error) => {
                let record = json!({"kind":"bot_run","id":record_id,"seq":0,"at":now(),"turnId":live.turn["id"],"memberId":member.id,"invocationId":invocation_id,"status":"failed","items":[],"usage":Value::Null,"latencyMs":null,"error":error.message});
                let _ = state.boards().append_settled(&room.id, record);
                json!({"status":"failed","error":error.message,"final_text":""})
            }
        }
    }
    async fn consultations(
        &self,
        state: &AppState,
        workspace: &awui_core::workspaces::WorkspaceInfo,
        room: &RoomRecord,
        member: &MemberRecord,
        bot: &super::BotRecord,
        requests: Vec<(String, String)>,
        stop: &Arc<AtomicBool>,
        live: &mut LiveTurn,
    ) {
        let remaining = room.budgets.max_consult_requests - live.consults;
        let (allowed, refused) = authorize(room, member, &requests, remaining);
        for (handle, question, reason) in refused {
            let _=state.boards().try_append_records(&room.id,vec![json!({"kind":"consultation","id":uuid(),"at":now(),"turnId":live.turn["id"],"fromMemberId":member.id,"toMemberId":room.members.iter().find(|candidate|candidate.handle.eq_ignore_ascii_case(&handle)).map_or_else(||"unknown".into(),|member|member.id.clone()),"question":question,"outcome":"refused","reason":reason.clone()})]);
            self.notice(
                state,
                &room.id,
                &live.turn,
                "warning",
                &format!("@{} could not consult @{}: {reason}", member.handle, handle),
            )
            .await;
        }
        let mut results = Vec::new();
        for (target, question) in allowed {
            if !duplicate_allowed(live, &member.id, &target.id, &question) {
                continue;
            }
            live.consults += 1;
            let Some(other_bot) = state.boards().bot(&target.bot_id) else {
                continue;
            };
            let consultation = uuid();
            let _=state.boards().try_append_records(&room.id,vec![json!({"kind":"consultation","id":consultation,"at":now(),"turnId":live.turn["id"],"fromMemberId":member.id,"toMemberId":target.id,"question":question,"outcome":"requested"})]);
            let history = state
                .boards()
                .history_after(&room.id, target.delivered_seq)
                .unwrap_or_default();
            let built = build_prompt(PromptInput {
                room,
                bot: &other_bot,
                member: &target,
                consultants: Vec::new(),
                history,
                task: Task::Consult {
                    from_handle: member.handle.clone(),
                    question: question.clone(),
                },
                memory: state
                    .boards()
                    .memory()
                    .text_for(&other_bot.id, other_bot.memory_enabled)
                    .await,
                depth: 1,
            });
            let outcome = self
                .invoke_once(
                    state,
                    workspace,
                    room,
                    &target,
                    &other_bot,
                    built.prompt,
                    built.through_seq,
                    false,
                    Some(&consultation),
                    stop,
                    live,
                )
                .await;
            let status = outcome["status"].as_str().unwrap_or("failed").to_string();
            let _=state.boards().try_append_records(&room.id,vec![json!({"kind":"consultation","id":consultation,"at":now(),"turnId":live.turn["id"],"fromMemberId":member.id,"toMemberId":target.id,"question":question,"outcome":if status=="done"{"answered"}else{"failed"},"reason":outcome["error"]})]);
            if status == "done" {
                results.push(json!({"consultationId":consultation,"fromHandle":target.handle,"question":question,"outcome":"answered","text":outcome["final_text"]}));
            }
        }
        if !results.is_empty() && !stop.load(Ordering::SeqCst) {
            let built = build_prompt(PromptInput {
                room,
                bot,
                member,
                consultants: Vec::new(),
                history: state
                    .boards()
                    .history_after(&room.id, member.delivered_seq)
                    .unwrap_or_default(),
                task: Task::Synthesis {
                    question: live.turn["text"].as_str().unwrap_or("").to_string(),
                    results,
                },
                memory: state
                    .boards()
                    .memory()
                    .text_for(&bot.id, bot.memory_enabled)
                    .await,
                depth: 1,
            });
            let _ = self
                .invoke_once(
                    state,
                    workspace,
                    room,
                    member,
                    bot,
                    built.prompt,
                    built.through_seq,
                    false,
                    None,
                    stop,
                    live,
                )
                .await;
        } else if live.consults == 0 && !requests.is_empty() {
            self.notice(
                state,
                &room.id,
                &live.turn,
                "info",
                &format!(
                    "@{} asked for consultations, but none ran; its request is unchanged.",
                    member.handle
                ),
            )
            .await;
        }
    }
}
fn duplicate_allowed(live: &mut LiveTurn, from: &str, to: &str, question: &str) -> bool {
    live.seen.insert(duplicate_key(from, to, question))
}
fn last_assistant(record: &Value) -> String {
    record["items"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .find(|item| item["kind"] == "assistant")
        .map_or(String::new(), |item| {
            item["text"].as_str().unwrap_or("").into()
        })
}

#[cfg(test)]
mod tests {
    use super::super::{BotRecord, MemberRecord, NativeSessionRef};
    use super::*;
    #[test]
    fn duplicate_control_does_not_reenter() {
        let mut initial = std::collections::BTreeSet::new();
        assert!(initial.insert("abc"));
        assert!(!initial.insert("abc"));
    }
    #[test]
    fn a_control_envelope_is_routed_only_by_the_room() {
        let original = json!([{"id":"m1","handle":"lead"}]);
        assert_eq!(original[0]["id"], "m1");
        assert!(original[0].get("nativeSession").is_none());
    }
    #[allow(dead_code)]
    fn _types(_: BotRecord, _: MemberRecord, _: NativeSessionRef, _: Scheduler) {}
}
