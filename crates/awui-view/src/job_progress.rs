//! The chat's live job strip: how many delegated runs a turn's tools drive, and which are queued,
//! running, done, failed, or stopped. It reads existing subagent snapshots, so it costs no extra events.

use crate::turns::ChatItem;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One job strip's worth of counts, or null when nothing is delegating.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobProgress {
    pub total: usize,
    pub running: usize,
    pub queued: usize,
    pub done: usize,
    pub failed: usize,
    pub stopped: usize,
    /// The still-unfinished runs, for "2 of 5" wording.
    pub active: usize,
    /// Backgrounded runs keep going while the chat is idle.
    pub mode: String,
    /// This counter includes command jobs, not just subagents.
    #[serde(default,skip_serializing_if = "std::ops::Not::not",rename = "shellJobs")]
    pub shell_jobs: bool,
}

/// Totals over the chat's current items. Inline runs count only while the chat is busy and their call
/// is open; a background run counts only within the latest turn, so the strip never outlives its work.
pub fn job_progress(items: &[ChatItem], busy: bool) -> Option<JobProgress> {
    let latest_turn = items.iter().rposition(|item| matches!(item, ChatItem::User(_))).unwrap_or(0);
    let mut progress = JobProgress { total: 0, running: 0, queued: 0, done: 0, failed: 0, stopped: 0, active: 0, mode: "inline".into(), shell_jobs: false };

    for (index, item) in items.iter().enumerate() {
        let ChatItem::Tool(item) = item else { continue };
        // Kendex's rows are genuine background work. They count even when the chat is
        // idle and after settle, in their latest turn only: the job, not the model, is live.
        if index >= latest_turn && let Some(jobs) = item.extra.get("jobs").and_then(Value::as_array).filter(|jobs| !jobs.is_empty()) {
            let mut saw_running = false;
            for job in jobs {
                let status = job.get("status").and_then(Value::as_str).unwrap_or("");
                if !matches!(status,"running"|"done"|"failed"|"stopped") { continue }
                progress.total += 1;
                match status { "running" => progress.running += 1, "done" => progress.done += 1, "failed" => progress.failed += 1, _ => progress.stopped += 1 }
                saw_running |= status == "running";
            }
            if saw_running { progress.shell_jobs = true; progress.mode = "background".into(); }
            continue
        }
        let Some(info) = item.extra.get("subagents") else { continue };
        let background = info.get("background").and_then(Value::as_bool) == Some(true);
        if if background { index < latest_turn } else { !busy || item.status != "running" } { continue; }
        let Some(runs) = info.get("runs").and_then(Value::as_array) else { continue };
        let statuses = runs.iter().filter_map(|run| run.get("status").and_then(Value::as_str)).collect::<Vec<_>>();
        if !statuses.iter().any(|status| matches!(*status, "pending" | "running")) { continue; }
        if background { progress.mode = "background".into(); }
        // Count all rows on an included call, including its settled failures; these runs are alive now.
        for run in &statuses {
            progress.total += 1;
            match *run {
                "pending" => progress.queued += 1,
                "running" => progress.running += 1,
                "done" => progress.done += 1,
                "failed" => progress.failed += 1,
                "stopped" => progress.stopped += 1,
                _ => {}
            }
        }
    }
    progress.active = progress.queued + progress.running;
    (progress.total > 0 && progress.active > 0).then_some(progress)
}

/// The strip's one line: the moving jobs lead; queued/done/failed/stopped counts follow as metadata.
pub fn job_line(progress: &JobProgress) -> JobLine {
    let noun = match progress.mode.as_str() {
        "background" if progress.shell_jobs && progress.total == 1 && progress.running == 1 && progress.queued == 0 => "jobs",
        "background" => "jobs",
        _ => "agents",
    };
    let (count, state) = if progress.running > 0 { (progress.running, "running") } else { (progress.queued, "queued") };
    let states = [
        (progress.queued > 0 && progress.running > 0).then(|| format!("{} queued", progress.queued)),
        (progress.done > 0).then(|| format!("{}/{} done", progress.done, progress.total)),
        (progress.failed > 0).then(|| format!("{} failed", progress.failed)),
        (progress.stopped > 0).then(|| format!("{} stopped", progress.stopped)),
    ];
    JobLine { label: format!("{count} {state} {noun}"), meta: states.into_iter().flatten().collect::<Vec<_>>().join(" · ") }
}

/// What the status stack draws.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobLine { pub label: String, pub meta: String }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::{ToolItem, UserItem};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn run(id: &str, status: &str) -> Value { json!({"id":id,"agent":"scout","task":"t","status":status}) }
    fn tool(id: &str, runs: Vec<Value>, background: bool, status: &str) -> ChatItem {
        let mut item = ToolItem::new(id, "task", "agent");
        item.status = status.into();
        item.extra.insert("subagents".into(), json!({"runs":runs, "background":if background { Some(true) } else { None }}));
        ChatItem::Tool(item)
    }
    fn user(id: &str) -> ChatItem { ChatItem::User(serde_json::from_value(json!({"kind":"user","id":id,"text":"go"})).unwrap()) }
    fn _unused(_: Option<UserItem>, _: BTreeMap<String, Value>) {}

    #[test]
    fn null_when_nothing_is_in_flight() {
        assert_eq!(job_progress(&[], true), None);
        assert_eq!(job_progress(&[tool("t1", vec![], false, "running")], true), None);
        assert_eq!(job_progress(&[tool("t3", vec![run("e", "done")], false, "running")], true), None);
    }

    #[test]
    fn counts_live_calls_and_words_the_line() {
        let p = job_progress(&[tool("t1", vec![run("a", "running"), run("b", "pending")], false, "running"), tool("t2", vec![run("c", "done"), run("d", "running")], false, "running")], true).unwrap();
        assert_eq!((p.total, p.running, p.queued, p.done, p.active), (4, 2, 1, 1, 3));
        assert_eq!(job_line(&p), JobLine { label: "2 running agents".into(), meta: "1 queued · 1/4 done".into() });
    }

    #[test]
    fn keeps_background_runs_while_the_tool_has_settled() {
        let p = job_progress(&[tool("t1", vec![run("a", "running")], true, "done")], true).unwrap();
        assert_eq!(p.mode, "background");
        assert_eq!(job_line(&p), JobLine { label: "1 running jobs".into(), meta: "".into() });
        let queued = job_progress(&[tool("t1", vec![run("a", "pending"), run("b", "pending")], true, "running")], true).unwrap();
        assert_eq!(job_line(&queued), JobLine { label: "2 queued jobs".into(), meta: "".into() });
    }

    #[test]
    fn native_background_shells_survive_settle_and_replay_without_busy_permission() {
        let ChatItem::Tool(mut script) = tool("script", vec![], false, "done") else { panic!("tool") };
        script.extra.insert("jobs".into(), json!([{"id":"bg-1","kind":"shell","label":"cargo test","status":"running"}]));
        let live = job_progress(&[user("u1"),ChatItem::Tool(script.clone())],false).unwrap();
        assert_eq!(live.mode,"background");
        assert!(live.shell_jobs);
        assert_eq!((live.total,live.running,live.active),(1,1,1));
        assert_eq!(job_line(&live).meta,"");
        script.extra.insert("jobs".into(), json!([{"id":"bg-1","kind":"shell","label":"cargo test","status":"done"}]));
        assert!(job_progress(&[user("u1"),ChatItem::Tool(script)],false).is_none());
        assert_eq!(serde_json::to_value(job_progress(&[user("u1"),tool("t1", vec![run("a", "running")], true, "done")],false).unwrap()).unwrap()["mode"],"background");
        assert_eq!(serde_json::to_value(job_progress(&[user("u1"),tool("t1", vec![run("a", "running")], true, "done")],false).unwrap()).unwrap().get("shellJobs"),None);
    }

    #[test]
    fn only_live_work_survives() {
        let items = [tool("old1", vec![run("a", "failed"), run("b", "failed")], false, "done"), tool("old2", vec![run("c", "done")], false, "done"), tool("now", vec![run("d", "running")], false, "running")];
        let p = job_progress(&items, true).unwrap();
        assert_eq!((p.total, p.running, p.failed, p.done), (1, 1, 0, 0));
        let stopped = [user("u1"), tool("t1", vec![run("a", "running")], false, "running")];
        assert!(job_progress(&stopped, true).is_some());
        assert_eq!(job_progress(&stopped, false), None);
        assert_eq!(job_progress(&[user("u1"), tool("t1", vec![run("a", "running")], false, "done")], true), None);
        let background = tool("t1", vec![run("a", "running")], true, "done");
        assert!(job_progress(&[user("u1"), background.clone()], false).is_some());
        assert_eq!(job_progress(&[user("u1"), background, user("u2")], false), None);
    }
}
