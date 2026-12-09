//! Terminal row selectors for delegated work and Team. These compose the web-shaped
//! models; drawing and server calls stay with the native client.
use crate::delegated_tasks::{DelegatedTaskView, guard_words, meta_text, scope_words, state_words, task_elapsed, task_line};
use crate::session_groups::ProjectSession;
use crate::team::{DelegatedSpend, TeamBot, TeamModel, TeamThread};
use awui_client::HarnessStatus;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRow {
    pub key: String,
    pub task: DelegatedTaskView,
    pub title: String,
    pub meta: String,
    pub status: crate::context_panel::StatusReadout,
    pub word: String,
    pub elapsed: String,
    pub line: Option<String>,
    pub scope: Option<String>,
    pub guard: Option<String>,
    pub finished: bool,
    pub reviewable: bool,
}

/// One worker as a terminal list draws it. Live tasks use their state; completed ones their outcome.
pub fn task_rows(tasks: &[DelegatedTaskView], now: f64, harness_name: impl Fn(&str) -> String) -> Vec<TaskRow> {
    tasks.iter().map(|task| TaskRow {
        key: task.id.clone(), title: if task.title.is_empty() { task.id.clone() } else { task.title.clone() }, meta: meta_text(task, &harness_name), status: crate::context_panel::task_readout(&crate::context_panel::DelegatedTaskView { id: task.id.clone(), child_chat_id: task.child_chat_id.clone(), title: task.title.clone(), harness_id: task.harness_id.clone(), state: task.state.clone(), outcome: task.outcome.clone(), reviewable: task.reviewable, ..Default::default() }), word: state_words(task).into(), elapsed: task_elapsed(task, now), line: task_line(task), scope: scope_words(task), guard: guard_words(task), finished: task.state == "result_available", reviewable: task.reviewable && task.state == "result_available", task: task.clone()
    }).collect()
}

pub fn move_row(count: usize, at: usize, by: i32) -> usize {
    if count == 0 { 0 } else { (at as i64 + i64::from(by)).clamp(0, count.saturating_sub(1) as i64) as usize }
}

pub fn row_window(total: usize, at: usize, height: usize) -> usize { (at as i64 - (height / 2) as i64).clamp(0, total.saturating_sub(height) as i64) as usize }
pub fn worker_count(n: usize) -> String { format!("{n} {}", if n == 1 { "worker" } else { "workers" }) }
pub fn clock_note(row: &TaskRow) -> String { format!("{} {}", if row.finished { "took" } else { "running" }, row.elapsed) }

/// A bot's full model, or one of its actual threads. No empty bot or group is invented.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TeamRow { Bot { key: String, bot: TeamBot }, Thread { key: String, bot: TeamBot, thread: TeamThread } }

pub fn team_bot_key(bot: &TeamBot) -> String { if bot.id.is_empty() { "bot:deleted".into() } else { format!("bot:{}", bot.id) } }
pub fn team_rows(model: &TeamModel, folded: &BTreeSet<String>) -> Vec<TeamRow> {
    model.bots.iter().flat_map(|bot| {
        let key = team_bot_key(bot);
        [TeamRow::Bot { key: key.clone(), bot: bot.clone() }].into_iter()
            .chain(if folded.contains(&key) { vec![] } else { bot.threads.iter().map(|thread| TeamRow::Thread { key: format!("thread:{}", thread.session.id), bot: bot.clone(), thread: thread.clone() }).collect() })
    }).collect()
}
pub fn move_team(rows: &[TeamRow], at: usize, by: i32) -> usize { move_row(rows.len(), at, by) }
pub fn team_fold(folded: &BTreeSet<String>, key: &str, open: bool) -> BTreeSet<String> {
    let mut next = folded.clone();
    if open { next.remove(key); } else { next.insert(key.into()); }
    next
}
pub fn toggle_team_fold(folded: &BTreeSet<String>, key: &str) -> BTreeSet<String> { team_fold(folded, key, folded.contains(key)) }
pub fn bot_facts(bot: &TeamBot) -> String {
    [bot.harness.as_ref().map(|harness| harness.display_name.clone()).or_else(|| bot.harness_id.clone()).unwrap_or_default(), bot.model.as_deref().map(crate::team::short_model).unwrap_or_default(), bot.thinking_level.clone().unwrap_or_default(), bot.capability.clone().unwrap_or_default(), bot.spend.clone()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}
pub fn thread_name(thread: &TeamThread) -> String { let title = crate::plain_title::plain_title(&thread.session.title); if title.is_empty() { "Bot chat".into() } else { title } }
pub fn thread_facts(thread: &TeamThread) -> String {
    let delegated_usage = thread.session.extra.get("delegated").and_then(|record| record.get("usage")).and_then(|usage| awui_client::SessionUsage::deserialize(usage).ok());
    let delegated = thread.session.extra.get("delegated").map(|record| DelegatedSpend { count: record.get("count").and_then(serde_json::Value::as_u64).unwrap_or(0) as usize, usage: delegated_usage.as_ref() });
    let spend = crate::team::thread_spend(thread.session.usage.as_ref(), delegated);
    [thread.harness_name.clone(), thread.model.as_deref().map(crate::team::short_model).unwrap_or_default(), spend.unwrap_or_default()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// Why a native client cannot open a thread, or null when its harness supports it.
pub fn open_thread_reason(harnesses: &[HarnessStatus], thread: &TeamThread) -> Option<String> {
    let Some(harness) = harnesses.iter().find(|harness| harness.id == thread.session.harness_id) else { return Some(format!("{} is not on this server", thread.harness_name)); };
    if harness.capabilities.web_only { return Some(format!("{} chats open in the web UI", harness.display_name)); }
    if !harness.available { return Some(format!("{} is not available{}", harness.display_name, harness.reason.as_deref().map_or_else(String::new, |reason| format!(": {reason}")))); }
    None
}
pub fn team_counts(model: &TeamModel) -> String {
    let threads: usize = model.bots.iter().map(|bot| bot.threads.len()).sum();
    format!("{} {} · {} {}", model.bots.len(), if model.bots.len() == 1 { "bot" } else { "bots" }, threads, if threads == 1 { "thread" } else { "threads" })
}
pub fn tagged_sessions(sessions: &[ProjectSession]) -> Vec<ProjectSession> { sessions.iter().filter(|session| session.bot.is_some()).cloned().collect() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lists_do_not_wrap_and_a_fold_keeps_its_bot() {
        assert_eq!(move_row(2, 0, -1), 0);
        assert_eq!(move_row(2, 0, 1), 1);
        assert_eq!(row_window(5, 3, 2), 2);
        let bot: TeamBot = serde_json::from_value(serde_json::json!({"id":"b1", "name":"Atlas", "deleted":false, "spend":"cost unavailable", "threads":[], "routines":[]})).unwrap();
        let model = TeamModel { bots: vec![bot], rooms: vec![] };
        assert_eq!(team_rows(&model, &BTreeSet::new()).len(), 1);
        assert_eq!(toggle_team_fold(&BTreeSet::new(), "bot:b1"), BTreeSet::from(["bot:b1".into()]));
        assert_eq!(worker_count(1), "1 worker");
    }
}
