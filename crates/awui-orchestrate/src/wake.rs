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
/// Every report gets an equal share, but never less than this: with more tasks than that leaves room for, the last
/// ones wait for the next prompt.
const MIN_SHARE: usize = 600;
/// The first report always fits its header, its error and the start of its answer, so no prompt goes out empty.
const FIRST_SHARE: usize = 1_200;
pub fn wake_report_with_budget(tasks: &[StoredTask], now: i64, budget: usize) -> WakeReport {
    let share = (budget.saturating_add(200) / tasks.len().max(1)).max(MIN_SHARE);
    let mut used = 0_usize;
    let mut blocks = Vec::new();
    let mut delivered = BTreeSet::new();
    let mut participants = Vec::new();
    let mut deferred = Vec::new();
    for task in tasks {
        participants.push(task.id.clone());
        let share = if blocks.is_empty() { share.max(FIRST_SHARE) } else { share };
        match report_block(task, now, share.min(budget.saturating_sub(used))) {
            Some(block) => {
                if task.wake.pending_since.is_some() { delivered.insert(task.id.clone()); }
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

/// One task's report within `allowed` characters, or nothing when its fixed lines alone need more.
fn report_block(task: &StoredTask, now: i64, allowed: usize) -> Option<String> {
    if task.outcome == Some(TaskOutcome::Cancelled) || task.notify == Notify::None { return None; }
    let header = format!("[awui delegate {} · {} · {} · {}]\n\"{}\"", task.id, task.outcome.map_or_else(|| task.state.to_string(), |outcome| outcome.to_string()), task.harness_id, format_elapsed(task.ended_at.unwrap_or(now) - task.created_at), take_chars(&task.title, 200).0);
    let scope = task.scope.as_ref().filter(|scope| scope.attempted > 0).map(|scope| format!("\n[write scope: {} attempted, {} blocked, {} landed outside]", scope.attempted, scope.blocked, scope.landed)).unwrap_or_default();
    let footer = format!("thread_read(\"{}\") for more; thread_send(\"{}\", …) to continue it.", task.id, task.id);
    let result = task.result.as_ref();
    let error = result.and_then(|result| result.error.as_ref()).map(|error| format!("\nError: {}", take_chars(error, MAX_ERROR_CHARS).0)).unwrap_or_default();
    // The answer takes what the lines around it leave; the 2 are its own line break and the footer's.
    let fixed = [&header, &scope, &error, &footer].iter().map(|part| part.chars().count()).sum::<usize>() + 2;
    if fixed > allowed { return None; }
    let body = answer_within(&task.id, result.map_or("", |result| result.final_text.as_str()).trim(), result.and_then(|result| result.omitted_chars).unwrap_or(0), allowed - fixed);
    let body = if body.is_empty() { body } else { format!("\n{body}") };
    Some(format!("{header}{scope}{body}{error}\n{footer}"))
}

/// An answer whole, or cut to `room` characters with the call that reads on.
fn answer_within(id: &TaskId, answer: &str, dropped: usize, room: usize) -> String {
    let total = answer.chars().count();
    if total == 0 { return String::new(); }
    let omission = if dropped > 0 { format!("\n[{dropped} chars more exceeded the 20000-character stored-result limit.]") } else { String::new() };
    if total + omission.chars().count() <= room { return format!("{answer}{omission}"); }
    let cut = room.saturating_sub(crate::results::continuation_hint(id, total, total).chars().count() + 1);
    if cut == 0 { return String::new(); }
    let preview = preview_result(id, answer, cut, dropped);
    if preview.next_offset.is_some() { return preview.text; }
    // Nowhere clean to cut (one long line, a table, a code block): the beginning of it says more than no report at
    // all, which is what the parent would get, and it would wait for ever.
    format!("{}\n{}", take_chars(answer, cut).0.trim_end(), crate::results::continuation_hint(id, total - cut.min(total), cut))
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
        wake: crate::TaskWake { pending_since: Some(1), ..Default::default() }, isolation: None, scope: None, computer: None, bot: None, access: None, role_id: None, replaces: None,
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
    fn a_long_answer_is_cut_and_never_left_out() {
        let mut tasks = [fixture_task("aa11aaaa", "first finding\nsecond finding"), fixture_task("bb22bbbb", "second answer"), fixture_task("cc33cccc", "third answer")];
        let text = wake_report_with_budget(&tasks, 1_000, MAX_WAKE_CHARS);
        for id in ["aa11aaaa", "bb22bbbb", "cc33cccc"] { assert!(text.text.contains(id)); }
        assert_eq!(text.delivered.len(), 3);
        tasks[2].result.as_mut().expect("third result").final_text = "x".repeat(20_000);
        // One line with nowhere clean to cut it, alone and beside others: a report goes out, within the bound, with the way to the rest.
        for tasks in [&tasks[2..], &tasks[..]] {
            let long = wake_report(tasks, 1_000);
            assert_eq!(long.delivered.len(), tasks.len());
            assert!(long.text.chars().count() <= MAX_WAKE_CHARS, "{}", long.text.chars().count());
            assert!(long.text.contains("xxxx\n[") && long.text.contains(" chars more: thread_read(\"cc33cccc\", { offset: "));
        }
        for block in [format!("| a | b |\n|---|---|\n{}", "| one | two |\n".repeat(900)), format!("```\n{}```", "let x = 1;\n".repeat(900))] {
            tasks[2].result.as_mut().expect("third result").final_text = block;
            assert_eq!(wake_report(&tasks[2..], 1_000).delivered.len(), 1);
        }
        // An error beside a long answer fits too.
        let result = tasks[2].result.as_mut().expect("third result");
        result.final_text = "word ".repeat(4_000); result.error = Some("e".repeat(2_000));
        let failed = wake_report(&tasks[2..], 1_000);
        assert_eq!(failed.delivered.len(), 1);
        assert!(failed.text.contains("Error: eee") && failed.text.chars().count() <= MAX_WAKE_CHARS);
        tasks[2].wake.pending_since = None;
        assert_eq!(wake_report(&tasks[2..], 1_000).delivered.len(), 0, "a report already read is not delivered again");
    }

    #[test]
    fn more_reports_than_one_prompt_holds_go_out_in_turns() {
        let mut left = (0..32).map(|at| fixture_task(&format!("{at:02}bb22bb"), &"finding ".repeat(400))).collect::<Vec<_>>();
        let mut prompts = 0;
        while !left.is_empty() {
            let report = wake_report(&left, 1_000);
            assert!(!report.delivered.is_empty(), "a prompt always carries a report");
            left.retain(|task| !report.delivered.contains(&task.id));
            prompts += 1;
        }
        assert!(prompts <= 5, "{prompts}");
    }
}
