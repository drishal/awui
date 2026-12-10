//! Per-membership Chat ownership: resume through the existing registry, not a second child.
//!
//! Only the invocation's projected items leave the room. A snapshot taken before sending
//! expires native history, and an open run keeps only the bounded head/tail it produced.
use awui_core::workspaces::{WorkspaceInfo, Workspaces};
use awui_harness::chats::{Chat, Status};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use super::{BoardError, MemberRecord, NativeSessionRef, RoomRecord};
use crate::app::AppState;

const MAX_RUN_ITEMS: usize = 400;

#[derive(Clone, Debug)]
pub struct InvocationContext {
    pub room: RoomRecord,
    pub member: MemberRecord,
    pub invocation_id: String,
    pub turn_id: String,
    pub record_id: String,
    pub consult_of: Option<String>,
}

#[derive(Default)]
pub struct Sessions {
    rooms: Mutex<HashMap<String, SessionRef>>,
}
impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoardSessions")
            .field(
                "rooms",
                &self.rooms.lock().map(|rooms| rooms.len()).unwrap_or(0),
            )
            .finish()
    }
}
#[derive(Clone)]
struct SessionRef {
    chat: Arc<Chat>,
}

fn invalid(code: &'static str, message: impl Into<String>) -> BoardError {
    BoardError {
        status: 422,
        code,
        message: message.into(),
    }
}
fn conflict(code: &'static str, message: impl Into<String>) -> BoardError {
    BoardError {
        status: 409,
        code,
        message: message.into(),
    }
}

/// The item is namespaced before a room stores it. Picture ids cannot outlive their original chat.
pub fn project_item(item: &Value, invocation: &str) -> Value {
    let mut projected = item.clone();
    let raw_id = item
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if projected["kind"] == "tool" {
        if let Some(map) = projected.as_object_mut() {
            map.remove("images");
        }
        if let Some(render)=awui_harness::render_token::html_render_ref(&json!({"htmlRender":projected["htmlRender"].clone()})) {
            projected["htmlRender"]=render;
        } else if let Some(map)=projected.as_object_mut() {map.remove("htmlRender");}
    }
    projected["id"] = json!(format!("{invocation}:{raw_id}"));
    if projected["kind"] == "request" {
        let native = item["request"]["id"]
            .as_str()
            .unwrap_or(&raw_id)
            .to_string();
        projected["request"]["id"] = json!(format!("{invocation}:{native}"));
    }
    projected
}

pub fn bound_items(items: &[Value], invocation: &str) -> Vec<Value> {
    bounded_items_for_record(
        &items
            .iter()
            .map(|item| project_item(item, invocation))
            .collect::<Vec<_>>(),
        invocation,
    )
}
fn bounded_items_for_record(items: &[Value], invocation: &str) -> Vec<Value> {
    let mut items = items.to_vec();
    if items.len() <= MAX_RUN_ITEMS {
        return items;
    }
    let omitted = items.len() - MAX_RUN_ITEMS;
    let tail = items.split_off(items.len() - (MAX_RUN_ITEMS - 101));
    let mut bounded = items;
    bounded.truncate(100);
    bounded.push(json!({"kind":"notice","id":format!("{invocation}:truncated"),"level":"warning","text":format!("{omitted} earlier run item{} were omitted so this run stays bounded.",if omitted==1{""}else{"s"})}));
    bounded.extend(tail);
    bounded
}

pub fn final_text(items: &[Value]) -> String {
    items
        .iter()
        .rev()
        .find(|item| {
            item["kind"] == "assistant" && !item["text"].as_str().unwrap_or("").trim().is_empty()
        })
        .and_then(|item| item["text"].as_str().map(str::to_string))
        .unwrap_or_default()
}

fn config_for(
    chat: &Chat,
    bot: &super::BotRecord,
    caps: &awui_harness::types::Capabilities,
) -> Result<(), BoardError> {
    let config = chat.config_json();
    let mut patch = serde_json::Map::new();
    let caps = caps.clone();
    if let Some(model) = &bot.model {
        if config["model"] != json!(model) {
            patch.insert("model".into(), json!(model));
        }
    }
    if let Some(level) = &bot.thinking_level {
        if !caps.supports_thinking_level {
            return Err(invalid(
                "stale_setting",
                "This harness has no thinking levels, so this bot's level cannot be applied",
            ));
        }
        if config["thinkingLevel"] != json!(level) {
            patch.insert("thinkingLevel".into(), json!(level));
        }
    }
    if let Some(mode) = &bot.permission_mode {
        if !caps.supports_permission_mode {
            return Err(invalid(
                "stale_setting",
                "This harness has no permission modes, so this bot's mode cannot be applied",
            ));
        }
        if config["permissionMode"] != json!(mode) {
            patch.insert("permissionMode".into(), json!(mode));
        }
    }
    if !patch.is_empty() {
        chat.set_config(&Value::Object(patch))
            .map(|_| ())
            .map_err(|(_, code)| invalid("stale_setting", code))?;
    }
    let confirmed = chat.config_json();
    if bot
        .model
        .as_ref()
        .is_some_and(|model| confirmed["model"] != json!(model))
    {
        return Err(invalid(
            "stale_setting",
            "The harness did not accept this bot's model",
        ));
    }
    if bot
        .thinking_level
        .as_ref()
        .is_some_and(|level| confirmed["thinkingLevel"] != json!(level))
    {
        return Err(invalid(
            "stale_setting",
            "The harness did not accept this bot's thinking level",
        ));
    }
    if bot
        .permission_mode
        .as_ref()
        .is_some_and(|mode| confirmed["permissionMode"] != json!(mode))
    {
        return Err(invalid(
            "stale_setting",
            "The harness did not accept this bot's permission mode",
        ));
    }
    Ok(())
}

fn newer_usage(after: Option<Value>, before: Option<Value>) -> Option<Value> {
    let Some(usage) = after else {
        return None;
    };
    if usage["input"].as_f64().is_none() && usage["steps"].as_f64().is_none() {
        return None;
    }
    let before = before.unwrap_or_else(|| json!({}));
    let delta = |key: &str| {
        ((usage[key].as_f64().unwrap_or(0.0) - before[key].as_f64().unwrap_or(0.0)).max(0.0) as i64)
    };
    let cost = match (usage["cost"].as_f64(), before["cost"].as_f64()) {
        (Some(after), Some(before)) => json!((after - before).max(0.0)),
        (Some(after), _) => json!(after),
        _ => Value::Null,
    };
    Some(
        json!({"turns":delta("turns"),"steps":delta("steps"),"input":delta("input"),"cachedInput":delta("cachedInput"),"cacheWrite":delta("cacheWrite"),"output":delta("output"),"cost":cost,"unpriced":if usage["cost"].is_null(){1}else{0}}),
    )
}
fn event_kind(frame: &Value) -> &str {
    frame["type"].as_str().unwrap_or("")
}

impl Sessions {
    pub fn new() -> Self {
        Self::default()
    }

    /// One invocation, with its own bounded projection. `stop` aborts only chats owned by this room.
    pub async fn invoke(
        &self,
        state: &AppState,
        context: &InvocationContext,
        bot: &super::BotRecord,
        workspace: &WorkspaceInfo,
        prompt: &str,
        stop: Arc<AtomicBool>,
        buffer_text: bool,
    ) -> Result<Value, BoardError> {
        if stop.load(Ordering::SeqCst) {
            return Err(conflict("stopped","The room stopped before this invocation started"));
        }
        let Some(adapter) = state.adapter_for(&bot.harness_id) else {
            return Err(invalid(
                "unknown_harness",
                format!("No harness \"{}\" is registered", bot.harness_id),
            ));
        };
        if !adapter.status().available {
            return Err(invalid("harness_unavailable", adapter.display_name()));
        }
        if let Some(native) = &context.member.native_session {
            if native.harness_id != adapter.id() {
                return Err(conflict(
                    "session_harness_mismatch",
                    "This membership's session belongs to another harness; reset the session first",
                ));
            }
        }
        let native_id = context
            .member
            .native_session
            .as_ref()
            .map(|native| native.native_id.clone());
        let history = native_id
            .as_deref()
            .map(|id| adapter.history(Path::new(&workspace.path), id))
            .unwrap_or_default();
        let before = native_id
            .as_deref()
            .and_then(|id| state.chats().live_for(adapter.id(), id));
        let chat = match (native_id.as_deref(), before) {
            (_, Some(existing)) if !matches!(existing.status(), Status::Disposed) => existing,
            (Some(id), _) => {
                state
                    .chats()
                    .create_with(adapter.as_ref(), workspace.clone(), Some(id), history)
            }
            (None, _) => state
                .chats()
                .create_bare(adapter.as_ref(), workspace.clone(), false),
        };
        chat.hide();
        chat.attach_bot(&bot.id, &bot.name, &bot.harness_id);
        if let Some(id) = native_id.as_deref() {
            adapter.hide_session(id);
        }
        config_for(&chat, bot, &adapter.capabilities())?;
        let native = chat.session_id().and_then(|session| {
            session
                .split_once(':')
                .map(|(_, native)| native.to_string())
        });
        if let Some(native) = native.as_deref() {
            let recorded = NativeSessionRef {
                harness_id: bot.harness_id.clone(),
                native_id: native.into(),
            };
            if context.member.native_session.as_ref() != Some(&recorded) {
                state
                    .boards()
                    .persist_native(&context.room.id, &context.member.id, recorded)?;
            }
            adapter.hide_session(native);
        }
        state
            .boards()
            .set_active_chat(&context.room.id, Some(chat.clone()));
        self.rooms
            .lock()
            .map_err(|_| invalid("internal", "The Board session map is unavailable"))?
            .insert(
                context.invocation_id.clone(),
                SessionRef { chat: chat.clone() },
            );
        let initial = chat.snapshot();
        let mut events = chat.subscribe(initial["lastEventId"].as_u64()).1;
        let started = std::time::Instant::now();
        let deadline = started
            + std::time::Duration::from_millis(state.boards().turn_timeout_ms(&context.room.id));
        chat.send(prompt);
        if context.member.native_session.is_none() {
            if let Some(native) = chat.session_id().and_then(|session| {
                session
                    .split_once(':')
                    .map(|(_, native)| native.to_string())
            }) {
                if let Err(error) = state.boards().persist_native(
                    &context.room.id,
                    &context.member.id,
                    NativeSessionRef {
                        harness_id: bot.harness_id.clone(),
                        native_id: native.clone(),
                    },
                ) {
                    return Err(error);
                }
                adapter.hide_session(&native);
            }
        }
        state
            .boards()
            .remember_invocation(&context.invocation_id, chat.clone());
        let mut projected = Vec::<Value>::new();
        loop {
            let event = tokio::time::timeout(std::time::Duration::from_millis(75), events.recv()).await;
            let timed_out=matches!(event,Err(_));
            let terminal_status=matches!(&event,Ok(Ok(frame)) if frame.event["type"]=="status"&&matches!(frame.event["status"].as_str(),Some("idle"|"error"|"disposed")));
            match event {
                Ok(Ok(frame)) => {
                    let event = &*frame.event;
                    match event_kind(event) {
                        "item" if event["item"]["kind"] != "user" => {
                            let item = project_item(&event["item"], &context.invocation_id);
                            if !buffer_text || item["kind"] != "assistant" {
                                state.boards().emit_room(&context.room.id,json!({"type":"item","invocationId":context.invocation_id,"item":item}));
                            }
                            if let Some(existing)=projected.iter_mut().find(|other|other["id"]==item["id"]) {*existing=item.clone();} else {projected.push(item.clone());}
                            if event["item"]["kind"] == "request" {
                                let row = json!({"id":item["request"]["id"],"turnId":context.turn_id,"memberId":context.member.id,"invocationId":context.invocation_id,"request":item["request"]});
                                state.boards().add_pending(&context.room.id, row);
                            }
                        }
                        "delta" => {
                            if !buffer_text {
                                let projected_delta = json!({"type":"delta","invocationId":context.invocation_id,"itemId":event["itemId"],"field":event["field"],"append":event["append"]});
                                state.boards().emit_room(&context.room.id, projected_delta);
                            }
                            let wanted = format!(
                                "{}:{}",
                                context.invocation_id,
                                event["itemId"].as_str().unwrap_or("")
                            );
                            if let Some(item) = projected.iter_mut().rev().find(|item| {
                                item["id"].as_str() == Some(wanted.as_str())
                                    && item["kind"] == "assistant"
                            }) {
                                if matches!(event["field"].as_str(),Some("text"|"thinking")) {
                                    let field=event["field"].as_str().unwrap_or("text");
                                    item[field]=json!(format!("{}{}",item[field].as_str().unwrap_or(""),event["append"].as_str().unwrap_or("")));
                                }
                            }
                        }
                        "request" => {
                            let mut request = event["request"].clone();
                            request["id"] = json!(format!(
                                "{}:{}",
                                context.invocation_id,
                                request["id"].as_str().unwrap_or("")
                            ));
                            let row = json!({"id":request["id"],"turnId":context.turn_id,"memberId":context.member.id,"invocationId":context.invocation_id,"request":request});
                            state.boards().add_pending(&context.room.id, row);
                        }
                        "request_resolved" => {
                            // The native response's name is stable; the room removes exactly its own projection.
                        }
                        _ => {}
                    }
                }
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
                Ok(Err(tokio::sync::broadcast::error::RecvError::Closed)) => break,
                Err(_) => {}
            }
            if stop.load(Ordering::SeqCst) || std::time::Instant::now() > deadline {
                chat.abort();
            }
            // Some harnesses report a native session only after the prompt starts. Claim that
            // assignment durably, then reuse the same Chat on the next invocation, never a second writer.
            if let Some(native)=chat.session_id().and_then(|session|session.split_once(':').map(|(_,native)|native.to_string())) {
                let current=state.boards().require_room(&context.room.id).ok().and_then(|room|room.members.into_iter().find(|member|member.id==context.member.id)).and_then(|member|member.native_session);
                if current.as_ref().is_none_or(|native_ref|&native_ref.native_id!=native.as_str()) {
                    state.boards().persist_native(&context.room.id,&context.member.id,NativeSessionRef{harness_id:bot.harness_id.clone(),native_id:native.clone()})?;
                    adapter.hide_session(native.as_str());
                }
            }
            let status_now = chat.status();
            if matches!(
                status_now,
                Status::Running | Status::Starting | Status::Compacting
            ) {
                if !chat.pending_requests().is_empty() {
                    let mut turn=state.boards().runtime_of(&context.room.id).1.unwrap_or_default();
                    if turn["id"]==json!(context.turn_id) && turn["state"]!="waiting_for_user" {
                        turn["state"]=json!("waiting_for_user");state.boards().emit_turn(&context.room.id,turn);
                    }
                }
                continue;
            }
            if matches!(status_now, Status::Idle | Status::Error) && (timed_out || terminal_status) {
                break;
            }
            if matches!(status_now, Status::Disposed) {
                break;
            }
        }
        let stopped = stop.load(Ordering::SeqCst) || std::time::Instant::now() > deadline;
        let settled_error = match chat.status() {
            Status::Error => Some("The harness reported an error"),
            Status::Disposed => Some("The chat was closed before the run settled"),
            _ => None,
        };
        if projected.is_empty() {
            projected = chat
                .items()
                .into_iter()
                .filter(|item| item["kind"] != "user" && item["kind"] != "request")
                .map(|item| project_item(&item, &context.invocation_id))
                .collect();
        } else {
            projected = projected
                .into_iter()
                .filter(|item| item["kind"] != "request")
                .collect();
        }
        for row in state.boards().runtime_of(&context.room.id).3 {
            if row["invocationId"].as_str() == Some(context.invocation_id.as_str()) {
                if let Some(id) = row["id"].as_str() {
                    state
                        .boards()
                        .remove_pending(&context.room.id, id, "The run ended");
                }
            }
        }
        let now = chat.config_json();
        let mut record = json!({"kind":"bot_run","id":context.record_id,"at":now_ms(),"turnId":context.turn_id,"memberId":context.member.id,"invocationId":context.invocation_id,
        "status":if stopped{"stopped"}else if settled_error.is_some(){"failed"}else{"done"},"model":now["model"],"thinkingLevel":now["thinkingLevel"],
        "items":bounded_items_for_record(&projected,&context.invocation_id),"usage":newer_usage(chat.snapshot().get("usage").cloned(),initial.get("usage").cloned()),"latencyMs":started.elapsed().as_millis()as i64,
        "error":settled_error,
        });
        if let Some(error) = settled_error {
            record["error"] = json!(error);
        } else if let Some(object) = record.as_object_mut() {
            object.remove("error");
        }
        if let Some(consult) = &context.consult_of {
            record["consultOf"] = json!(consult);
        }
        record["turnId"] = json!(context.turn_id);
        state.boards().set_active_chat(&context.room.id, None);
        // The durable native session stays the membership's; this controller only watches
        // during invocation so idle reaping is not held open by a subscription.
        drop(events);
        drop(chat);
        state.boards().forget_invocation(&context.invocation_id);
        self.rooms
            .lock()
            .map_err(|_| invalid("internal", "The Board session map is unavailable"))?
            .remove(&context.invocation_id);
        Ok(record)
    }

    pub async fn dispose_room(&self, room_id: &str) {
        let chats = self
            .rooms
            .lock()
            .map(|mut rooms| rooms.drain().map(|(_, entry)| entry).collect::<Vec<_>>())
            .unwrap_or_default();
        for entry in chats {
            entry.chat.dispose("The room was closed");
        }
    }

    pub fn active_chat(&self, invocation: &str) -> Option<Arc<Chat>> {
        self.rooms
            .lock()
            .ok()?
            .get(invocation)
            .map(|entry| entry.chat.clone())
    }
}
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub async fn resolve_workspace(
    state: &AppState,
    rooms: &Workspaces,
    room: &RoomRecord,
) -> Result<WorkspaceInfo, BoardError> {
    if let Ok(workspace) = rooms.get(&room.workspace_id).await {
        if workspace.path == room.workspace_path {
            return Ok(workspace);
        }
        return Err(conflict(
            "workspace_changed",
            "This room's project folder moved; open it again in the app before running the room",
        ));
    }
    let workspace = rooms
        .open(&room.workspace_path)
        .await
        .map_err(|error| BoardError {
            status: 404,
            code: "missing_project",
            message: error.message,
        })?;
    if workspace.id != room.workspace_id {
        return Err(conflict(
            "workspace_changed",
            "This room's project folder moved; open it again in the app before running the room",
        ));
    }
    let _ = state;
    Ok(workspace)
}

pub fn owned_native_ids(rooms: &[RoomRecord]) -> std::collections::BTreeSet<String> {
    rooms
        .iter()
        .flat_map(|room| {
            room.members
                .iter()
                .filter_map(|member| member.native_session.clone())
                .chain(room.tombstones.clone())
        })
        .map(|native| format!("{}:{}", native.harness_id, native.native_id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_projection_namespaces_and_strips_transcript_picture_references() {
        let first = project_item(
            &json!({"kind":"tool","id":"r1","images":[{"id":"image"}]}),
            "inv",
        );
        assert_eq!(first["id"], "inv:r1");
        assert!(first.get("images").is_none());
        let items=(0..405).map(|index|json!({"kind":"assistant","id":format!("a{index}"),"text":index.to_string()})).collect::<Vec<_>>();
        let bounded = bound_items(&items, "inv");
        assert_eq!(bounded.len(), 400);
        assert!(
            bounded[100]["text"]
                .as_str()
                .unwrap_or("")
                .contains("omitted")
        );
        assert_eq!(bounded.last().unwrap()["id"], "inv:a404");
    }
    #[test]
    fn only_the_final_answer_is_a_control_candidate() {
        let items = vec![
            project_item(
                &json!({"kind":"assistant","id":"one","text":"first"}),
                "inv",
            ),
            project_item(&json!({"kind":"assistant","id":"two","text":"last"}), "inv"),
        ];
        assert_eq!(final_text(&items), "last");
    }
    #[test]
    fn native_ownership_keeps_reset_tombstones() {
        let mut member = MemberRecord {
            id: "m".into(),
            bot_id: "b".into(),
            handle: "h".into(),
            rank: 0,
            can_lead: true,
            consultable: true,
            consultants: Vec::new(),
            enabled: true,
            native_session: Some(NativeSessionRef {
                harness_id: "fake".into(),
                native_id: "n1".into(),
            }),
            delivered_seq: 0,
            session_revision: 0,
        };
        let second = NativeSessionRef {
            harness_id: "fake".into(),
            native_id: "n2".into(),
        };
        member.session_revision = 1;
        let room = RoomRecord {
            id: "r".into(),
            name: "R".into(),
            topic: None,
            workspace_id: "w".into(),
            workspace_name: "w".into(),
            workspace_path: "/w".into(),
            archived: false,
            lead_member_id: None,
            members: vec![member],
            budgets: Default::default(),
            tombstones: vec![second],
            created_at: 1,
            updated_at: 1,
        };
        assert!(owned_native_ids(&[room.clone()]).contains("fake:n1"));
        assert!(owned_native_ids(&[room]).contains("fake:n2"));
    }
}
