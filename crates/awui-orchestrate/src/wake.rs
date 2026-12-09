//! Push-first delivery. A wake has one stable identity and one all-members barrier.
//! Selection and wording are pure; orchestration alone advances the delivery ledger.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{results::preview_result, types::{format_elapsed, StoredTask, TaskId, TaskOutcome, Notify, MAX_ERROR_CHARS}, lifecycle::WakeId};

pub const WAKE_COALESCE_MS: i64 = 2_500;
pub const WAKE_RETRY_MS: i64 = 5_000;
pub const MAX_WAKE_ATTEMPTS: u32 = 3;
pub const MAX_WAKE_CHARS: usize = 6_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeMemberKey { pub task_generation: u32, pub position: u64 }
impl WakeMemberKey { pub fn new(task: &StoredTask) -> Self { Self { task_generation: task.generation, position: 0 } } }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryState {
    Undelivered,
    Claimed { wake_id: WakeId, parent_version: u64 },
    Sent,
    Delivered,
    Superseded,
    Cancelled,
    Silent,
    RetryExhausted,
}
impl DeliveryState {
    pub fn delivered(self) -> bool { matches!(self, Self::Sent | Self::Delivered) }
    /// Only an uninterrupted pending state can be consumed by a final explicit read.
    pub fn should_flush(self) -> bool { matches!(self, Self::Undelivered | Self::Claimed { .. } | Self::RetryExhausted) }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WakeReport {
    pub text: String,
    pub delivered: BTreeSet<TaskId>,
    pub participants: Vec<TaskId>,
}

/// All selected participants are included in the envelope or in the still-readable listing.
/// Nothing outside the returned `delivered` set may be cleared after the parent is prompted.
pub fn wake_report(tasks: &[StoredTask], now: i64) -> WakeReport {
    wake_report_with_budget(tasks, now, MAX_WAKE_CHARS)
}
pub fn wake_report_with_budget(tasks: &[StoredTask], now: i64, budget: usize) -> WakeReport {
    let count = tasks.len().max(1);
    let share = budget.saturating_add(200) / count;
    let mut used = 0_usize;
    let mut blocks = Vec::new();
    let mut delivered = BTreeSet::new();
    let mut participants = Vec::new();
    let mut deferred = Vec::new();
    for task in tasks {
        participants.push(task.id.clone());
        match report_block(task, now, tasks.len(), share, budget.saturating_sub(used)) {
            Some(block) => {
                if task.wake.pending_since.is_some() { delivered.insert(task.id.clone()); }
                delivered.insert(task.id.clone());
                used = used.saturating_add(block.chars().count() + if blocks.is_empty() { 0 } else { 2 });
                blocks.push(block);
            }
            None => deferred.push(task.id.clone()),
        }
    }
    if !deferred.is_empty() {
        blocks.push(format!("[{} more result{} did not fit: {}. They stay queued until thread_read.]", deferred.len(), if deferred.len() == 1 { "" } else { "s" }, deferred.iter().map(|id| {
            let task = tasks.iter().find(|task| &task.id == id);
            format!("{id} ({} chars)", task.and_then(|task| task.result.as_ref()).map_or(0, |result| result.final_text.chars().count()))
        }).collect::<Vec<_>>().join(", ")));
    }
    WakeReport { text: blocks.join("\n\n"), delivered, participants }
}

fn report_block(task: &StoredTask, now: i64, count: usize, share: usize, left: usize) -> Option<String> {
    if task.outcome == Some(TaskOutcome::Cancelled) || task.notify == Notify::None { return None; }
    // Single tasks get the whole bound, plural members never exceed their assigned share.
    let allowed = if count == 1 { left.min(MAX_WAKE_CHARS + 200) } else { left.min(share) };
    let header = format!("[awui delegate {} · {} · {} · {}]\n\"{}\"", task.id, task.outcome.map_or_else(|| task.state.to_string(), |outcome| outcome.to_string()), task.harness_id, format_elapsed(task.ended_at.unwrap_or(now) - task.created_at), task.title);
    let scope = task.scope.as_ref().filter(|scope| scope.attempted > 0).map(|scope| format!("\n[write scope: {} attempted, {} blocked, {} landed outside]", scope.attempted, scope.blocked, scope.landed)).unwrap_or_default();
    let footer = format!("thread_read(\"{}\") for more; thread_send(\"{}\", …) to continue it.", task.id, task.id);
    let prefix_len = header.chars().count() + scope.chars().count();
    let result = task.result.as_ref();
    let answer = result.map_or("", |result| result.final_text.as_str()).trim();
    let available = allowed.saturating_sub(prefix_len + footer.chars().count() + 4);
    let full = result.map_or(0, |result| result.final_text.chars().count());
    let guess = available.saturating_sub(48);
    let offset = if full > 0 && full > guess { 0 } else { guess };
    let available = available.saturating_sub(if full > 0 { crate::results::continuation_hint(&task.id, full, offset).chars().count() + 1 } else { 0 });
    let raw_preview = preview_result(&task.id, answer, available.max(1), result.map_or(0, |result| result.omitted_chars.unwrap_or(0)));
    let preview = if raw_preview.next_offset.is_none() && answer.chars().count() > allowed { return None; } else { raw_preview };
    let error = result.and_then(|result| result.error.as_ref()).map(|error| format!("\nError: {}", take_chars(error, MAX_ERROR_CHARS).0)).unwrap_or_default();
    let answer = if preview.next_offset.is_none() && preview.omitted_chars.unwrap_or(0) > 0 { format!("{}\n[{} chars more exceeded the 20000-character stored-result limit.]", preview.text, preview.omitted_chars.unwrap_or(0)) } else { preview.text };
    let body = if answer.is_empty() { String::new() } else { format!("\n{answer}") };
    let block = format!("{header}{scope}{body}{error}\n{footer}");
    (block.chars().count() <= allowed).then_some(block)
}

fn take_chars(text: &str, limit: usize) -> (&str, usize) { text.char_indices().nth(limit).map_or((text, text.chars().count()), |(byte, _)| (&text[..byte], limit)) }

#[cfg(test)]
pub(crate) fn fixture_task(id: &str, text: &str) -> StoredTask {
    let report = crate::results::assemble_report(&[crate::results::ChildItem::assistant(text)]);
    StoredTask {
        id: TaskId::parse(id).unwrap(), parent_chat_id: crate::ChatId::parse("parent").unwrap(), child_chat_id: None,
        title: format!("task {id}"), harness_id: crate::HarnessId::parse("fake").unwrap(), model: None, role: String::new(), profile: None,
        depth: 1, state: crate::TaskState::ResultAvailable, outcome: Some(TaskOutcome::Done), created_at: 0, ended_at: Some(1_000),
        activity: None, result: Some(crate::TaskResult { final_text: report.text, source_chars: Some(report.source_chars), omitted_chars: Some(report.omitted_chars), error: None, usage: None }),
        asking: None, workspace_path: "/work".into(), parent_title: None, parent_session_id: None, child_session_id: None, generation: 0,
        cancel_requested_at: None, completion_group: None, notify: Notify::Wake, client_request_id: None,
        wake: crate::TaskWake { pending_since: Some(1), ..Default::default() }, isolation: None, scope: None, peer: None, bot: None, access: None, role_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_normal_report_arrives_in_one_message() {
        let text = wake_report(&[fixture_task("aa11aaaa", "first answer"), fixture_task("bb22bbbb", "second answer")], 1_000);
        assert!(text.text.contains("[awui delegate aa11aaaa · done · fake"));
        assert!(text.text.contains("second answer"));
        assert!(text.text.contains("thread_read(\"bb22bbbb\")"));
        assert_eq!(text.delivered.len(), 2);
    }

    #[test]
    fn equal_shares_name_even_the_answers_which_did_not_fit() {
        let mut tasks = [fixture_task("aa11aaaa", "first finding\nsecond finding"), fixture_task("bb22bbbb", "second answer"), fixture_task("cc33cccc", "third answer")];
        let text = wake_report_with_budget(&tasks, 1_000, MAX_WAKE_CHARS);
        for id in ["aa11aaaa", "bb22bbbb", "cc33cccc"] { assert!(text.text.contains(id)); }
        assert_eq!(text.delivered.len(), 3);
        tasks[2].result.as_mut().expect("third result").final_text = "x".repeat(20_000);
        let overflow = wake_report(&tasks[2..], 1_000);
        assert!(overflow.text.contains("cc33cccc (20000 chars)"));
        assert!(overflow.text.contains("did not fit"));
        assert!(overflow.delivered.is_empty());
        tasks[0].wake.pending_since = None;
        assert_eq!(wake_report(&tasks[2..], 1_000).delivered.len(), 0);
    }
}
