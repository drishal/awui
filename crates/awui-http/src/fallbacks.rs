use std::sync::Arc;

use awui_core::user_config::{FallbackEntry, FallbackHow, FallbackMode, FallbackSettings};
use awui_harness::chats::{Chat, Status};
use awui_view::{
    limit_stop::{LimitStop, limit_stop},
    turns::{ChatItem, ChatStatus},
    usage::UsageLimitsInput,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{app::AppState, security::now_ms};

pub const PROMPT: &str = "Continue the task.";

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Destination {
    harness: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Lineage {
    hops: usize,
    entry: Destination,
    visited: Vec<Destination>,
}

#[derive(Clone)]
pub struct Offer {
    pub stop: LimitStop,
    pub entry: FallbackEntry,
    pub how: FallbackHow,
    pub lineage: Lineage,
    pub target: String,
}

impl Offer {
    pub fn id(&self) -> String { format!("fallback:{}", self.stop.id) }
}

fn choices<'a>(
    settings: &'a FallbackSettings,
    current: &'a Destination,
    lineage: Option<&'a Lineage>,
) -> impl Iterator<Item = &'a FallbackEntry> {
    let start = lineage.and_then(|past| settings.chain.iter().position(|entry| {
        entry.harness == past.entry.harness && entry.model == past.entry.model
    })).map_or(0, |position| position + 1);
    settings.chain.iter().skip(start).filter(move |entry| {
        lineage.map_or(0, |past| past.hops) < settings.max_hops
            && !std::iter::once(current).chain(lineage.into_iter().flat_map(|past| &past.visited)).any(|visited| {
                entry.harness == visited.harness && (entry.model.is_none() || entry.model == visited.model)
            })
    })
}

pub fn detect(chat: &Chat, limits: Option<&UsageLimitsInput>, source: &str) -> Option<LimitStop> {
    use chrono::{Duration, Local, Offset};
    let status = match chat.status() {
        Status::Idle => ChatStatus::Idle,
        Status::Error => ChatStatus::Error,
        _ => return None,
    };
    let items = chat.with_items(|items| {
        let start = items.iter().rposition(|item| item["kind"] == "user").unwrap_or(0);
        items[start..].iter()
            .filter(|item| matches!(item["kind"].as_str(), Some("assistant" | "notice" | "user")))
            .filter_map(|item| serde_json::from_value::<ChatItem>(item.clone()).ok())
            .collect::<Vec<_>>()
    });
    let now = Local::now();
    let offset = now.offset().fix().local_minus_utc() as f64 * 1000.0;
    let tomorrow_offset = (now + Duration::days(1)).offset().fix().local_minus_utc() as f64 * 1000.0;
    limit_stop(&items, status, limits, source, now.timestamp_millis() as f64, offset, tomorrow_offset)
}

pub fn reset_time(stop: &LimitStop) -> Option<i64> {
    let now = now_ms();
    stop.resets_at.map(|at| at as i64).filter(|at| *at > now && *at <= now + 24 * 86_400_000)
}

pub fn wait(chat: &Arc<Chat>, stop: &LimitStop) -> Option<i64> {
    chat.schedule_continue(Some(reset_time(stop)?)).ok().flatten()
}

pub fn current(chat: &Chat, stop: &LimitStop) -> bool {
    detect(chat, None, "").is_some_and(|current| current.id == stop.id)
}

pub async fn recover(state: AppState, chat: Arc<Chat>) {
    let Some(session) = chat.session_id() else { return };
    if chat.lineage().is_some() || chat.side_id().is_some() || chat.is_hidden()
        || !chat.pending_requests().is_empty() || !chat.fallback_ready() { return; }
    let Some(detected) = detect(&chat, None, "") else { return };
    let config = state.user_config();
    let settings = config.as_ref().map_or(&state.config().fallbacks, |read| &read.config.fallbacks);
    if settings.chain.is_empty() { return; }
    if !chat.mark_fallback_seen(&detected.id) { return; }
    let adapters = state.harnesses();
    let name = adapters.iter().find(|h| h.id == chat.harness_id).map_or(chat.harness_id.as_str(), |h| &h.display_name);
    let stop = if detected.resets_at.is_none() {
        let view = state.limits().get_rest(state.adapters().into()).await;
        let limits = serde_json::from_value(json!({ "accounts": view.accounts, "errors": view.errors })).ok();
        detect(&chat, limits.as_ref(), name).filter(|stop| stop.id == detected.id).unwrap_or(detected)
    } else { detected };
    let native = session.split_once(':').map(|(_, native)| native);
    let previous = state.handoff_grants().for_chat(&chat.chat_id, &chat.harness_id, native).and_then(|grant| grant.fallback);
    let current_agent = Destination { harness: chat.harness_id.clone(), model: chat.config_json()["model"].as_str().map(str::to_owned) };
    let target = if settings.on_limit == FallbackMode::Wait { None } else {
        let disabled = config.as_ref().map_or(&[][..], |read| read.config.harnesses_off.as_slice());
        choices(settings, &current_agent, previous.as_ref()).find_map(|entry| {
            let status = adapters.iter().find(|h| h.id == entry.harness && h.available && !disabled.contains(&h.id))?;
            let caps = &status.capabilities;
            if (entry.model.is_some() && !caps.supports_model_selection) || (entry.thinking.is_some() && !caps.supports_thinking_level) { return None; }
            Some((entry.clone(), status.display_name.clone()))
        })
    };
    let Some(_claim) = chat.claim_handoff(true) else { return };
    if !chat.fallback_ready() || !current(&chat, &stop) { return; }
    let Some((entry, name)) = target else {
        if settings.on_limit != FallbackMode::Ask { wait(&chat, &stop); }
        return;
    };
    let target = entry.model.as_ref().map_or_else(|| name.clone(), |model| format!("{name} · {model}"));
    let (hops, mut visited) = previous.map_or((0, Vec::new()), |past| (past.hops, past.visited));
    visited.push(current_agent);
    let lineage = Lineage { hops: hops + 1, entry: Destination { harness: entry.harness.clone(), model: entry.model.clone() }, visited };
    let offer = Offer { stop, entry, how: settings.how, lineage, target };
    if settings.on_limit == FallbackMode::Ask {
        state.store_fallback_offer(&chat, offer);
        return;
    }
    let response = crate::app::move_after_limit(&state, &chat, &offer).await;
    if !response.status().is_success() && current(&chat, &offer.stop) {
        chat.note("Fallback could not start.", None);
        wait(&chat, &offer.stop);
    }
}
